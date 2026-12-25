// SPDX-License-Identifier: GPL-3.0-or-later
//! `scripts/stage.sh` sourced in bash (it runs nothing when sourced): the tree an installed
//! kokeWM reads, staged in the repository's `target/` (m3-plan K2): the skel as the data
//! directory's `skel/`, and the C# policy host published into the library directory's
//! `policy/`, with `kokewm.portal` for xdg-desktop-portal; and the online restore of the host's packages that a package's build makes
//! before it (`stage_restore`). A stand-in `dotnet` restores and publishes; nothing is built.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use crate::artifacts::Artifacts;
use crate::tty_run_script::sourced;

const SCRIPT: &str = "scripts/stage.sh";
const TREE: &str = "0123456789ab-feedfacecafe-0badc0ffee00";
/// The skel of the test's repository, as `data/skel`.
const SKEL: [(&str, &str); 3] = [
    ("skel.toml", "sdk_api = 1\n"),
    ("config.toml", "#[power]\n"),
    ("policy/Default.cs", "class Default {}\n"),
];

/// The test's repository's `data/kokewm.portal`.
const PORTAL: &str = "[portal]\n";

/// The skill of the test's repository, as `data/skills`.
const SKILL: &str = "kokewm-computer-use/SKILL.md";

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(SCRIPT)
}

/// A repository in `dir` with its `data/skel`, its `target/` (with an earlier stage's
/// file), a directory beside it with a file, and a stand-in `dotnet` that notes each call
/// in `calls` and, publishing, makes the dll named in `--output`.
struct StageRepo {
    dir: PathBuf,
    repo: PathBuf,
}

impl StageRepo {
    /// The files that staging must not remove.
    const KEPT: [&str; 2] = ["repo/data/kept", "outside/kept"];

    fn new(dir: PathBuf) -> Self {
        let repo = dir.join("repo");
        for (file, text) in SKEL {
            let path = repo.join("data/skel").join(file);
            fs::create_dir_all(path.parent().expect("a parent")).expect("the skel");
            fs::write(path, text).expect("a file of the skel");
        }
        for (file, text) in [
            (SKILL, "[cli](references/cli.md)\n"),
            ("kokewm-computer-use/references/cli.md", "# CLI\n"),
            ("kokewm-computer-use/samples/task/Program.cs", "\n"),
            ("kokewm-computer-use/samples/task/bin/old.dll", "\n"),
            ("kokewm-computer-use/samples/task/obj/old.json", "\n"),
        ] {
            let path = repo.join("data/skills").join(file);
            fs::create_dir_all(path.parent().expect("a parent")).expect("the skill");
            fs::write(path, text).expect("a file of the skill");
        }
        fs::write(repo.join("data/kokewm.portal"), PORTAL).expect("the portal's file");
        fs::create_dir_all(repo.join("target/stage/usr/share/kokewm")).expect("an earlier stage");
        fs::write(repo.join("target/stage/usr/share/kokewm/stale"), b"").expect("a stale file");
        fs::create_dir(dir.join("outside")).expect("the directory beside it");
        for kept in Self::KEPT {
            fs::write(dir.join(kept), b"").expect("a kept file");
        }
        let bin = dir.join("bin");
        fs::create_dir(&bin).expect("the stand-ins' directory");
        let dotnet = bin.join("dotnet");
        fs::write(
            &dotnet,
            format!(
                "#!/bin/bash\nprintf '%s\\n' \"$*\" >>'{}'\n\
                 [[ $* == *Koke.Agent.Sdk* && -e '{}' ]] && exit 1\n\
                 project=$2\nwhile (($#)); do if [[ $1 == --output ]]; then\n\
                 if [[ $project == sdk/* ]]; then touch \"$2/Koke.Agent.Sdk.\"{{dll,xml,pdb,deps.json}}\n\
                 else : >\"$2/Koke.Policy.Launcher.dll\"; fi; fi; shift; done\n",
                dir.join("calls").display(),
                dir.join("sdk-fails").display()
            ),
        )
        .expect("the stand-in dotnet");
        fs::set_permissions(&dotnet, fs::Permissions::from_mode(0o755))
            .expect("an executable stand-in");
        Self { dir, repo }
    }

    /// `stage_tree DIR` from the repository's root, with the stand-in `dotnet` first in
    /// `PATH`: its exit code.
    fn stage(&self, dir: &str) -> i32 {
        self.call(
            "stage_tree \"$3\" \"$4\"",
            &[
                &dir.replace("$fixture", self.dir.to_str().expect("a UTF-8 path")),
                TREE,
            ],
        )
    }

    /// `stage_restore` from the repository's root, with the stand-in `dotnet` first in
    /// `PATH`: its exit code.
    fn restore(&self) -> i32 {
        self.call("stage_restore", &[])
    }

    /// The function call `call` (its arguments from `$3` on, given in `args`) from the
    /// repository's root, with the stand-in `dotnet` first in `PATH`: its exit code.
    fn call(&self, call: &str, args: &[&str]) -> i32 {
        let bin = self.dir.join("bin");
        let mut all = vec![
            self.repo.to_str().expect("a UTF-8 path"),
            bin.to_str().expect("a UTF-8 path"),
        ];
        all.extend_from_slice(args);
        let out = sourced(
            &script(),
            &format!("cd \"$1\" || exit 98\nPATH=\"$2:$PATH\" {call}\necho \"status=$?\""),
            &all,
        );
        out.trim_end()
            .rsplit_once("status=")
            .and_then(|(_, status)| status.parse().ok())
            .unwrap_or_else(|| panic!("{call} {args:?}: no status in {out:?}"))
    }

    fn calls(&self) -> String {
        fs::read_to_string(self.dir.join("calls")).unwrap_or_default()
    }
}

/// The tree is staged in `target/stage` (or any directory inside `target/`), emptied
/// first: the skel as it is in `data/skel`, and the policy host (Koke.Policy.Launcher)
/// published into `usr/lib/kokewm/policy` with the tree's build ID.
#[test]
fn staging_copies_the_skel_and_publishes_the_launcher() {
    let artifacts = Artifacts::new("stage_tree_inside");
    for (case, dir) in ["target/stage", "$fixture/repo/target/other-stage"]
        .into_iter()
        .enumerate()
    {
        let fixture = StageRepo::new(artifacts.path(&case.to_string()));
        let root = fixture.repo.join(dir.replace("$fixture/repo/", ""));

        let status = fixture.stage(dir);

        assert_eq!(status, 0, "{dir}: {}", fixture.calls());
        let share = root.join("usr/share/kokewm");
        for (file, text) in SKEL {
            assert_eq!(
                fs::read_to_string(share.join("skel").join(file)).expect(file),
                text,
                "{dir}"
            );
        }
        assert_eq!(
            fs::read_to_string(root.join("usr/share/xdg-desktop-portal/portals/kokewm.portal"))
                .expect("kokewm.portal"),
            PORTAL,
            "{dir}"
        );
        assert!(!root.join("usr/share/kokewm/stale").exists(), "{dir}");
        let policy = root.join("usr/lib/kokewm/policy");
        assert!(policy.join("Koke.Policy.Launcher.dll").is_file(), "{dir}");
        assert_eq!(
            fs::read_to_string(policy.join("BUILD"))
                .expect("BUILD")
                .trim(),
            TREE
        );
        assert!(
            fixture
                .calls()
                .lines()
                .any(|call| call.starts_with("publish ")
                    && call.contains("policy/Koke.Policy.Launcher/Koke.Policy.Launcher.csproj")),
            "{}",
            fixture.calls()
        );
        for kept in StageRepo::KEPT {
            assert!(fixture.dir.join(kept).exists(), "{dir}: {kept} is gone");
        }
    }
}

/// The skill keeps its relative references also through a link to it, without what a
/// sample's build left; of the published agent SDK only the assembly and its documentation
/// are staged. A failed publish fails the stage.
#[test]
fn staging_adds_the_skill_and_the_agent_sdk() {
    let artifacts = Artifacts::new("stage_tree_agent");
    let fixture = StageRepo::new(artifacts.path("fixture"));

    assert_eq!(fixture.stage("target/stage"), 0, "{}", fixture.calls());

    let usr = fixture.repo.join("target/stage/usr");
    let skill = usr.join("share/kokewm/skills/kokewm-computer-use");
    let link = fixture.dir.join("linked-skill");
    std::os::unix::fs::symlink(&skill, &link).expect("the user's link");
    assert!(link.join("SKILL.md").is_file());
    assert!(link.join("references/cli.md").is_file());
    assert!(link.join("samples/task/Program.cs").is_file());
    for left in ["bin", "obj"] {
        assert!(!skill.join("samples/task").join(left).exists(), "{left}");
        assert!(
            fixture
                .repo
                .join("data/skills/kokewm-computer-use/samples/task")
                .join(left)
                .exists(),
            "the source's {left} was removed"
        );
    }
    let mut sdk: Vec<_> = fs::read_dir(usr.join("lib/kokewm/agent-sdk"))
        .expect("the SDK")
        .map(|entry| entry.expect("an entry").file_name())
        .collect();
    sdk.sort();
    assert_eq!(sdk, ["Koke.Agent.Sdk.dll", "Koke.Agent.Sdk.xml"]);

    fs::write(fixture.dir.join("sdk-fails"), b"").expect("the mark");
    assert_ne!(fixture.stage("target/stage"), 0);
}

/// A mistyped DIR (the repository, its data, `target/` itself, a path out of it) is
/// refused before anything is emptied, and nothing runs.
#[test]
fn staging_refuses_a_directory_outside_target() {
    let artifacts = Artifacts::new("stage_tree_outside");
    let mut wrong = Vec::new();
    for (case, dir) in [
        "$fixture/outside",
        "data",
        "target",
        "target/",
        "target/../data",
        "$fixture/repo",
        ".",
    ]
    .into_iter()
    .enumerate()
    {
        let fixture = StageRepo::new(artifacts.path(&case.to_string()));

        let status = fixture.stage(dir);

        let gone: Vec<_> = StageRepo::KEPT
            .into_iter()
            .chain(["repo/data/skel/skel.toml"])
            .filter(|kept| !fixture.dir.join(kept).exists())
            .collect();
        let calls = fixture.calls();
        if status != 2 || !gone.is_empty() || !calls.is_empty() {
            wrong.push(format!(
                "{dir}: status {status}, gone {gone:?}, dotnet ran {calls:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// `stage_restore` (a package's `prepare()`, `scripts/system-install.sh fetch`) restores the
/// staged host's packages (Koke.Policy.Launcher's, whose lock holds the compiler's too) from
/// the repository's root into the local NuGet cache: from nuget.org alone
/// (`policy/nuget.config`, no `--source`), locked to its lock file, with NuGet's audit off (a
/// vulnerability published after a release would fail its build: the warnings are errors).
/// It stages nothing.
#[test]
fn restoring_takes_the_launchers_packages_locked_from_the_config_alone() {
    let artifacts = Artifacts::new("stage_restore");
    let fixture = StageRepo::new(artifacts.path("fixture"));

    let status = fixture.restore();

    assert_eq!(status, 0, "{}", fixture.calls());
    assert_eq!(
        fixture.calls(),
        "restore policy/Koke.Policy.Launcher/Koke.Policy.Launcher.csproj \
         --configfile policy/nuget.config --locked-mode --disable-build-servers \
         -p:NuGetAudit=false\n"
    );
    assert!(
        fixture
            .repo
            .join("target/stage/usr/share/kokewm/stale")
            .exists(),
        "the earlier stage was emptied"
    );
}
