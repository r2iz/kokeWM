// SPDX-License-Identifier: GPL-3.0-or-later
//! `scripts/policy-host.sh` sourced in bash (it runs nothing when sourced): the `[policy]`
//! section a session's configuration takes from the published C# host (M2 W7; S6b, U4)
//! names the host only when it is published for the source tree as it is, and publishing
//! empties only a directory inside the repository's `target/`.

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};

use crate::artifacts::Artifacts;
use crate::tty_run_script::sourced;

const SCRIPT: &str = "scripts/policy-host.sh";
/// The published host's dll, as the script names it.
const DLL: &str = "Koke.Policy.Default.dll";
const TREE: &str = "0123456789ab-feedfacecafe-0badc0ffee00";

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(SCRIPT)
}

/// The section for the published directory `dir` and the tree [`TREE`], and the function's
/// exit code.
fn section(dir: &Path) -> (String, i32) {
    let out = sourced(
        &script(),
        "policy_host_section \"$1\" \"$2\"; echo \"status=$?\"",
        &[dir.to_str().expect("a UTF-8 path"), TREE],
    );
    let (text, status) = out
        .trim_end()
        .rsplit_once("status=")
        .unwrap_or_else(|| panic!("no status in {out:?}"));
    (text.to_owned(), status.parse().expect("an exit code"))
}

/// A published directory in `artifacts` with the dll and, if given, a BUILD file.
fn published(artifacts: &Artifacts, build: Option<&str>) -> PathBuf {
    let dir = artifacts.path("published");
    fs::create_dir(&dir).expect("the published directory");
    fs::write(dir.join(DLL), b"").expect("the dll");
    if let Some(build) = build {
        fs::write(dir.join("BUILD"), format!("{build}\n")).expect("the BUILD file");
    }
    dir
}

/// The lines of `text` that are not TOML comments.
fn settings(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .collect()
}

#[test]
fn the_section_names_the_host_published_for_this_tree() {
    let artifacts = Artifacts::new("policy_host_section_published");
    let dir = published(&artifacts, Some(TREE));

    let (text, status) = section(&dir);

    assert_eq!(status, 0, "{text}");
    let dll = dir.join(DLL);
    assert_eq!(
        settings(&text),
        [
            "[policy]".to_owned(),
            format!(
                "host = [\"env\", \"DOTNET_EnableDiagnostics=0\", \"dotnet\", \"{}\"]",
                dll.display()
            )
        ],
        "{text}"
    );
}

#[test]
fn without_a_published_host_the_section_says_why() {
    let artifacts = Artifacts::new("policy_host_section_unpublished");
    let dir = artifacts.path("published");

    let (text, status) = section(&dir);

    assert_eq!(status, 1, "{text}");
    assert!(settings(&text).is_empty(), "comments only: {text}");
    assert!(text.contains("is not published"), "{text}");
    assert!(text.contains("FloatingPolicy"), "{text}");
}

#[test]
fn a_host_published_for_another_tree_is_not_named() {
    for build in [Some("0123456789ab-000000000000-0badc0ffee00"), None] {
        let artifacts = Artifacts::new("policy_host_section_other_tree");
        let dir = published(&artifacts, build);

        let (text, status) = section(&dir);

        assert_eq!(status, 1, "{build:?}: {text}");
        assert!(
            settings(&text).is_empty(),
            "{build:?}: comments only: {text}"
        );
        assert!(text.contains(TREE), "{build:?}: {text}");
        if let Some(build) = build {
            assert!(text.contains(build), "{text}");
        }
    }
}

/// With a pid file (S6b's s6-policy, whose user kills the host by its pid), the host kokeWM
/// starts writes its pid there and execs `dotnet` with the same environment, so that the pid
/// is the host's: the section's argument vector run with a stand-in `dotnet`.
#[test]
fn the_section_can_have_the_host_write_its_pid() {
    let artifacts = Artifacts::new("policy_host_section_pid_file");
    let dir = published(&artifacts, Some(TREE));
    let pid_file = artifacts.path("policy.pid");
    let out = sourced(
        &script(),
        "policy_host_section \"$1\" \"$2\" \"$3\"",
        &[
            dir.to_str().expect("a UTF-8 path"),
            TREE,
            pid_file.to_str().expect("a UTF-8 path"),
        ],
    );
    let host = settings(&out)
        .into_iter()
        .find_map(|l| l.strip_prefix("host = [")?.strip_suffix(']'))
        .unwrap_or_else(|| panic!("no host in {out}"));
    let argv: Vec<String> = host
        .strip_prefix('"')
        .and_then(|words| words.strip_suffix('"'))
        .unwrap_or_else(|| panic!("a TOML array of strings: {host}"))
        .split("\", \"")
        .map(|word| word.replace("\\\"", "\"").replace("\\\\", "\\"))
        .collect();
    assert_eq!(argv[..2], ["/bin/sh", "-c"], "{out}");
    assert_eq!(argv[3], pid_file.to_str().unwrap(), "{out}");
    let dll = dir.join(DLL);
    assert_eq!(
        argv[4..],
        [
            "env",
            "DOTNET_EnableDiagnostics=0",
            "dotnet",
            dll.to_str().unwrap()
        ],
        "{out}"
    );

    let bin = artifacts.path("bin");
    fs::create_dir(&bin).expect("the stand-ins' directory");
    let dotnet = bin.join("dotnet");
    fs::write(
        &dotnet,
        "#!/bin/sh\necho \"pid=$$ diagnostics=$DOTNET_EnableDiagnostics dll=$1\"\n",
    )
    .expect("the stand-in dotnet");
    fs::set_permissions(&dotnet, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .expect("an executable stand-in");
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    )))
    .expect("a PATH");
    let ran = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .env("PATH", path)
        .output()
        .expect("the host's command runs");
    assert!(ran.status.success(), "{ran:?}");
    let pid = fs::read_to_string(&pid_file).expect("the pid file");
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout).trim(),
        format!("pid={} diagnostics=0 dll={}", pid.trim(), dll.display()),
        "the pid written is the host's"
    );
}

/// A repository for `policy_host_publish`, in `dir`: its `target/` (or, given `target`, a
/// link to that directory in its place) and its `policy/` with a file each, a directory
/// beside it with a file, `target/link` to that directory, and a stand-in `dotnet` that
/// leaves `ran` beside the repository and fails.
struct PublishRepo {
    dir: PathBuf,
    repo: PathBuf,
}

impl PublishRepo {
    /// The files that publishing must not empty a directory of.
    const KEPT: [&str; 3] = ["repo/target/keep", "repo/policy/keep", "outside/keep"];

    fn new(dir: PathBuf, target: Option<&str>) -> Self {
        let repo = dir.join("repo");
        fs::create_dir_all(repo.join("policy")).expect("the repository");
        match target {
            Some(to) => {
                fs::create_dir_all(dir.join(to)).expect("the target directory elsewhere");
                symlink(Path::new("..").join(to), repo.join("target")).expect("the link");
            }
            None => fs::create_dir(repo.join("target")).expect("the target directory"),
        }
        fs::create_dir(dir.join("outside")).expect("the directory beside it");
        for kept in Self::KEPT {
            fs::write(dir.join(kept), b"").expect("a kept file");
        }
        symlink("../../outside", repo.join("target/link")).expect("the link out");
        let bin = dir.join("bin");
        fs::create_dir(&bin).expect("the stand-ins' directory");
        let dotnet = bin.join("dotnet");
        fs::write(
            &dotnet,
            format!("#!/bin/sh\n: >'{}'\nexit 1\n", dir.join("ran").display()),
        )
        .expect("the stand-in dotnet");
        fs::set_permissions(&dotnet, fs::Permissions::from_mode(0o755))
            .expect("an executable stand-in");
        Self { dir, repo }
    }

    /// `policy_host_publish DIR` from the repository's root, with the stand-in `dotnet`
    /// first in `PATH`: its exit code.
    fn publish(&self, dir: &str) -> i32 {
        let out = sourced(
            &script(),
            "cd \"$1\" || exit 98\nPATH=\"$2:$PATH\" policy_host_publish \"$3\" \"$4\"\n\
             echo \"status=$?\"",
            &[
                self.repo.to_str().expect("a UTF-8 path"),
                self.dir.join("bin").to_str().expect("a UTF-8 path"),
                dir,
                TREE,
            ],
        );
        out.trim_end()
            .rsplit_once("status=")
            .and_then(|(_, status)| status.parse().ok())
            .unwrap_or_else(|| panic!("{dir}: no status in {out:?}"))
    }

    /// `dir` with `$fixture` in it standing for the fixture's directory.
    fn path(&self, dir: &str) -> String {
        dir.replace("$fixture", self.dir.to_str().expect("a UTF-8 path"))
    }

    fn ran(&self) -> bool {
        self.dir.join("ran").exists()
    }
}

/// B10-02: a mistyped DIR (the repository itself, its sources, `target/` itself, a path out
/// of it through `..` or a link) is refused before anything is emptied, and nothing runs.
#[test]
fn publishing_refuses_a_directory_outside_target() {
    let artifacts = Artifacts::new("policy_host_publish_outside");
    let mut wrong = Vec::new();
    for (case, dir) in [
        "$fixture/outside",
        "policy",
        "target",
        "target/",
        "target/.",
        "target/../policy",
        "target/link",
        "target/link/",
        "target/link/policy",
        "$fixture/repo",
        "$fixture/repo/target",
        ".",
    ]
    .into_iter()
    .enumerate()
    {
        let fixture = PublishRepo::new(artifacts.path(&case.to_string()), None);

        let status = fixture.publish(&fixture.path(dir));

        let gone: Vec<_> = PublishRepo::KEPT
            .into_iter()
            .filter(|kept| !fixture.dir.join(kept).exists())
            .collect();
        let ran = fixture.ran();
        if status != 2 || !gone.is_empty() || ran {
            wrong.push(format!(
                "{dir}: status {status}, gone {gone:?}, dotnet ran {ran}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Inside `target/` (the subject's default, check-cs.sh's absolute one, M3's staging),
/// publishing empties the directory and goes on, also when `target` links elsewhere.
#[test]
fn publishing_empties_a_directory_under_target() {
    let artifacts = Artifacts::new("policy_host_publish_inside");
    for (case, (target, dir)) in [
        (None, "target/tty-subject/policy"),
        (None, "$fixture/repo/target/check-cs/published"),
        (None, "target/stage/usr/lib/kokewm"),
        (Some("disk/target"), "target/tty-subject/policy"),
        (
            Some("disk/target"),
            "$fixture/repo/target/check-cs/published",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let fixture = PublishRepo::new(artifacts.path(&case.to_string()), target);
        let dir = fixture.path(dir);
        let published = fixture.repo.join(&dir);
        fs::create_dir_all(&published).expect("an earlier publish");
        fs::write(published.join("stale"), b"").expect("an earlier file");

        let status = fixture.publish(&dir);

        assert_eq!(status, 1, "{dir}: the stand-in dotnet fails");
        assert!(fixture.ran(), "{dir}: dotnet did not run");
        assert!(published.is_dir(), "{dir}");
        assert!(!published.join("stale").exists(), "{dir}: not emptied");
        assert!(!published.join("BUILD").exists(), "{dir}");
        for kept in PublishRepo::KEPT {
            assert!(fixture.dir.join(kept).exists(), "{dir}: {kept} is gone");
        }
    }
}
