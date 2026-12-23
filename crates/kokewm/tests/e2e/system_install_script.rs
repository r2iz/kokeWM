// SPDX-License-Identifier: GPL-3.0-or-later
//! `scripts/system-install.sh`, the packagers' entry (a PKGBUILD's `prepare()`, `build()`
//! and `package()`: `fetch`, `build` and `install DESTDIR [LICENSE_NAME]`;
//! `docs/design/system-install-plan.md`), driven from tests in a copy of the files it reads,
//! without `.git`. Stand-ins come first in `PATH`: `cargo` notes each call and makes binaries
//! that name the build ID where cargo would put them (and answers `tree` and `metadata`,
//! noted apart, with one crate: [`license_bundle_script::one_of_each`]), `dotnet` notes each
//! call, restores one package into the NuGet packages folder and publishes an empty dll,
//! `rustc` names a sysroot of rustup's layout, `pkg-config` names an include directory of one
//! SPA header (so the bundle reads none of the host's), and `git` notes each call and fails;
//! one test puts `find` and `sed` stand-ins that fail on a mark ([`Tree::failing`]). The
//! memory cap is held (`KOKEWM_CAPPED`) but in the test of the cap itself, whose
//! `systemd-run` is a stand-in too. The home and the XDG directories are
//! the test's own, every command starts from none of the caller's variables but `PATH` and
//! `LANG` ([`fixture_command`]) under the umask 077, and `install` writes into a DESTDIR in
//! the test's artifacts: nothing reaches the network, systemd, the user's home or `/usr`.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::artifacts::Artifacts;
use crate::install_session_script::{
    FEED_VARS, PORTAL_OWN_DIRS_VAR, fixture_command, portal_own_dirs,
};
use crate::license_bundle_script::{
    Answers, METADATA_CALL, ONE_CRATE, ONE_NUGET, SPA_CALL, SPA_HOLDERS, TREE_CALL, one_of_each,
};

const SCRIPT: &str = "scripts/system-install.sh";
const LAUNCHER: &str = "scripts/kokewm-session.sh";
const TEMPLATE: &str = "data/session/kokewm.desktop.in";
/// What the script runs, sources or installs from the repository.
const COPIED: [&str; 14] = [
    SCRIPT,
    "scripts/license-bundle.sh",
    "scripts/package-target.sh",
    "scripts/stage.sh",
    "scripts/policy-host.sh",
    "scripts/capped.sh",
    LAUNCHER,
    TEMPLATE,
    "data/kokewm-portals.conf",
    "data/kokewm.portal",
    "data/man/kokectl.1",
    "data/completions/kokectl.bash",
    "data/completions/_kokectl",
    "data/completions/kokectl.fish",
    "policy/nuget.config",
];
/// The skel of the test's repository, as `data/skel`, with each file's mode there: one is
/// executable (as a hook script would be), which the package installs 755.
const SKEL: [(&str, &str, u32); 3] = [
    ("skel.toml", "sdk_api = 1\n", 0o644),
    ("policy/Default.cs", "class Default {}\n", 0o644),
    ("bin/hook.sh", "#!/bin/sh\n", 0o755),
];
/// The skill of the test's repository, as `data/skills`: a sample's build must stay out.
const SKILLS: [(&str, &str, u32); 2] = [
    (
        "kokewm-computer-use/SKILL.md",
        "---\nname: kokewm-computer-use\n---\n",
        0o644,
    ),
    ("kokewm-computer-use/references/cli.md", "# CLI\n", 0o644),
];
/// What the package holds of the agent SDK.
const AGENT_SDK_FILES: [&str; 2] = ["Koke.Agent.Sdk.dll", "Koke.Agent.Sdk.xml"];
/// A build ID as a PKGBUILD gives it (`$pkgver-$pkgrel`).
const ID: &str = "0.1.0.r1234.abcdef012345-1";
/// The triple `build` compiles for: the notices bundle's (`cargo tree --target`).
const TARGET: &str = "x86_64-unknown-linux-gnu";
/// The policy host's project, whose packages `fetch` restores.
const LAUNCHER_PROJECT: &str = "policy/Koke.Policy.Launcher/Koke.Policy.Launcher.csproj";
/// What `install` puts under DESTDIR but the two trees and the notices bundle: each file's
/// path, its source in the repository (none for the build's binaries and the session entry,
/// which are checked on their own) and its mode.
const PACKAGE_FILES: [(&str, Option<&str>, u32); 10] = [
    ("usr/bin/kokewm", None, 0o755),
    ("usr/bin/kokectl", None, 0o755),
    ("usr/bin/kokewm-session", Some(LAUNCHER), 0o755),
    ("usr/share/wayland-sessions/kokewm.desktop", None, 0o644),
    (
        "usr/share/xdg-desktop-portal/kokewm-portals.conf",
        Some("data/kokewm-portals.conf"),
        0o644,
    ),
    (
        "usr/share/xdg-desktop-portal/portals/kokewm.portal",
        Some("data/kokewm.portal"),
        0o644,
    ),
    (
        "usr/share/man/man1/kokectl.1",
        Some("data/man/kokectl.1"),
        0o644,
    ),
    (
        "usr/share/bash-completion/completions/kokectl",
        Some("data/completions/kokectl.bash"),
        0o644,
    ),
    (
        "usr/share/zsh/site-functions/_kokectl",
        Some("data/completions/_kokectl"),
        0o644,
    ),
    (
        "usr/share/fish/vendor_completions.d/kokectl.fish",
        Some("data/completions/kokectl.fish"),
        0o644,
    ),
];
/// The notices of the copied code that `install` put in the license directory before the
/// notices bundle took their place.
const OLD_LICENSE_FILES: [&str; 3] = [
    "LICENSE-smithay.txt",
    "LICENSE-drm-ffi",
    "LICENSE-wayland-backend.txt",
];
/// The session entry the package installs.
const ENTRY: &str = "usr/share/wayland-sessions/kokewm.desktop";
/// The policy host's files the stand-in `dotnet` publishes (and the stage's BUILD).
const POLICY_FILES: [&str; 2] = ["Koke.Policy.Launcher.dll", "BUILD"];

/// The workspace root.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn output(command: &mut Command) -> Output {
    command
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {command:?}: {e}"))
}

fn write(path: &Path, contents: &str, mode: u32) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// The program `name` as the test's own `PATH` finds it.
fn system_program(name: &str) -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|program| program.is_file())
        .unwrap_or_else(|| panic!("no {name} in PATH"))
}

/// The `--target` of a noted cargo call (its arguments: what comes before the first `|`).
fn target_of(call: &str) -> Option<String> {
    let mut words = call.split('|').next()?.split_whitespace();
    words.find(|word| *word == "--target")?;
    words.next().map(str::to_owned)
}

/// The package's name and comment in GDM's list.
const ENTRY_NAME: &str = "kokeWM";
const ENTRY_COMMENT: &str = "kokeWM, a floating Wayland compositor";

/// The session entry the package installs: the template with the package's values.
fn expected_entry() -> String {
    read(&workspace().join(TEMPLATE))
        .replace("@NAME@", ENTRY_NAME)
        .replace("@COMMENT@", ENTRY_COMMENT)
        .replace("@LAUNCHER@", "/usr/bin/kokewm-session")
}

/// A path's kind and mode, as a snapshot holds it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Entry {
    Dir(u32),
    File(u32, u64),
    Link(PathBuf),
}

/// Every path under `dir` (links not followed), relative to it, with its kind and mode,
/// leaving out the directories named in `skip` (relative to `dir`).
fn snapshot(dir: &Path, skip: &[&str]) -> Vec<(PathBuf, Entry)> {
    fn walk(base: &Path, dir: &Path, skip: &[&str], into: &mut Vec<(PathBuf, Entry)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let relative = path.strip_prefix(base).unwrap().to_path_buf();
            if skip.iter().any(|s| relative == Path::new(s)) {
                continue;
            }
            let meta = fs::symlink_metadata(&path).unwrap();
            let mode = meta.permissions().mode() & 0o7777;
            if meta.file_type().is_symlink() {
                into.push((relative, Entry::Link(fs::read_link(&path).unwrap())));
            } else if meta.is_dir() {
                into.push((relative, Entry::Dir(mode)));
                walk(base, &path, skip, into);
            } else {
                into.push((relative, Entry::File(mode, meta.len())));
            }
        }
    }
    let mut paths = Vec::new();
    if dir.exists() {
        walk(dir, dir, skip, &mut paths);
    }
    paths.sort();
    paths
}

/// A copy of the files the script reads ([`COPIED`] and a skel) without `.git`; stand-ins
/// for `cargo`, `dotnet` and `git` first in `PATH`; a home and the system's XDG directories in
/// the test's artifacts.
struct Tree {
    artifacts: Artifacts,
    root: PathBuf,
    bin: PathBuf,
    home: PathBuf,
    answers: Answers,
}

impl Tree {
    /// The artifacts the runs' outputs go into, left out of [`Self::outside`].
    const RUNS: &str = "runs";

    fn new(test: &str) -> Self {
        let artifacts = Artifacts::new(test);
        let root = artifacts.path("repo");
        for file in COPIED {
            let to = root.join(file);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::copy(workspace().join(file), &to)
                .unwrap_or_else(|e| panic!("cannot copy {file}: {e}"));
        }
        for (file, text, mode) in SKEL {
            write(&root.join("data/skel").join(file), text, mode);
        }
        for (file, text, mode) in SKILLS {
            write(&root.join("data/skills").join(file), text, mode);
        }
        let bin = artifacts.path("bin");
        let answers = one_of_each(&artifacts, &root, &bin);
        let tree = Self {
            bin,
            home: artifacts.path("home"),
            artifacts,
            root,
            answers,
        };
        for dir in [
            tree.home.clone(),
            tree.artifacts.path("system/etc/xdg"),
            tree.artifacts.path("system/usr/share"),
            tree.artifacts.path(Self::RUNS),
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        tree.stand_ins();
        tree.native_arch("x86_64");
        tree
    }

    fn native_arch(&self, arch: &str) {
        write(
            &self.bin.join("uname"),
            &format!("#!/bin/sh\necho {arch}\n"),
            0o755,
        );
    }

    /// `cargo` answers `tree` and `metadata` from [`Answers`], noting the arguments, the
    /// target directory and the wrappers it is given, and its directory in `cargo-queries`;
    /// otherwise it notes its arguments and the variables that
    /// matter in `cargo-calls`, fails when `cargo-fails` is there, and otherwise, building,
    /// makes kokewm and kokectl where cargo would put them (`$CARGO_TARGET_DIR/<triple>/session/`
    /// for the triple of `--target`, else of `$CARGO_BUILD_TARGET`; else
    /// `$CARGO_TARGET_DIR/session/`), each naming `$KOKEWM_BUILD_ID` (or what `cargo-names`
    /// holds), but the one `cargo-skips` names (removed instead). `dotnet` notes its arguments
    /// and the variables that matter in `dotnet-calls`, fails when `dotnet-fails` is there, and
    /// otherwise restores the package of [`Answers`] into `$NUGET_PACKAGES` and publishes an
    /// empty dll into `--output`. `git` notes its arguments in `git-calls` and fails.
    fn stand_ins(&self) {
        write(
            &self.bin.join("cargo"),
            &format!(
                "#!/bin/bash\n\
                 if [[ $1 == tree || $1 == metadata ]]; then\n\
                   printf '%s|CARGO_TARGET_DIR=%s|RUSTC_WRAPPER=%s|CARGO_BUILD_RUSTC_WRAPPER=%s\
                 |RUSTC_WORKSPACE_WRAPPER=%s|CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER=%s|PWD=%s\\n' \
                   \"$*\" \"${{CARGO_TARGET_DIR-unset}}\" \"${{RUSTC_WRAPPER-unset}}\" \
                   \"${{CARGO_BUILD_RUSTC_WRAPPER-unset}}\" \"${{RUSTC_WORKSPACE_WRAPPER-unset}}\" \
                   \"${{CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER-unset}}\" \"$PWD\" >>'{queries}'\n\
                   [[ $1 == tree ]] && exec cat '{tree}'\n\
                   exec cat '{metadata}'\n\
                 fi\n\
                 echo \"$*|KOKEWM_BUILD_ID=${{KOKEWM_BUILD_ID-unset}}\
                 |KOKEWM_DATADIR=${{KOKEWM_DATADIR-unset}}|KOKEWM_LIBDIR=${{KOKEWM_LIBDIR-unset}}\
                 |CARGO_TARGET_DIR=${{CARGO_TARGET_DIR-unset}}|RUSTC_WRAPPER=${{RUSTC_WRAPPER-unset}}\
                 |CARGO_BUILD_RUSTC_WRAPPER=${{CARGO_BUILD_RUSTC_WRAPPER-unset}}\
                 |RUSTC_WORKSPACE_WRAPPER=${{RUSTC_WORKSPACE_WRAPPER-unset}}\
                 |CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER=${{CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER-unset}}\
                 |KOKEWM_CAPPED=${{KOKEWM_CAPPED-unset}}|PWD=$PWD\" >>'{calls}'\n\
                 [[ -e '{fails}' ]] && exit 101\n\
                 [[ $1 == build ]] || exit 0\n\
                 names=$KOKEWM_BUILD_ID\n\
                 [[ -e '{names}' ]] && names=$(cat '{names}')\n\
                 skips=\n\
                 [[ -e '{skips}' ]] && skips=$(cat '{skips}')\n\
                 target=${{CARGO_BUILD_TARGET-}}\n\
                 args=(\"$@\")\n\
                 for ((i = 0; i < ${{#args[@]}}; i++)); do\n\
                   [[ ${{args[i]}} == --target ]] && target=${{args[i + 1]}}\n\
                 done\n\
                 out=$CARGO_TARGET_DIR${{target:+/$target}}/session\nmkdir -p \"$out\"\n\
                 for b in kokewm kokectl; do\n\
                   if [[ $b == \"$skips\" ]]; then rm -f \"$out/$b\"; continue; fi\n\
                   printf '#!/bin/sh\\n# not %s, built as %s\\n' \"$b\" \"$names\" >\"$out/$b\"\n\
                   chmod 755 \"$out/$b\"\n\
                 done\n",
                calls = self.artifacts.path("cargo-calls").display(),
                fails = self.artifacts.path("cargo-fails").display(),
                names = self.artifacts.path("cargo-names").display(),
                skips = self.artifacts.path("cargo-skips").display(),
                queries = self.artifacts.path("cargo-queries").display(),
                tree = self.answers.tree.display(),
                metadata = self.answers.metadata.display(),
            ),
            0o755,
        );
        write(
            &self.bin.join("dotnet"),
            &format!(
                "#!/bin/bash\n\
                 feeds=$({{ compgen -e | grep -i -x -E \
                 'restore(sources|additionalprojectsources|fallbackfolders|additionalprojectfallbackfolders(excludes)?)'; \
                 compgen -e | grep -x NUGET_FALLBACK_PACKAGES; }} | sort | paste -s -d, -)\n\
                 echo \"$*|NUGET_PACKAGES=${{NUGET_PACKAGES-unset}}|DOTNET_CLI_HOME=${{DOTNET_CLI_HOME-unset}}\
                 |TMPDIR=${{TMPDIR-unset}}|DISPLAY=${{DISPLAY-unset}}|WAYLAND_DISPLAY=${{WAYLAND_DISPLAY-unset}}\
                 |feeds=$feeds\" >>'{calls}'\n\
                 [[ -e '{fails}' ]] && exit 1\n\
                 [[ $1 == restore ]] && mkdir -p \"$NUGET_PACKAGES\" && cp -R '{nuget}/.' \"$NUGET_PACKAGES/\"\n\
                 project=$2\n\
                 while (($#)); do\n\
                   if [[ $1 == --output ]]; then\n\
                     if [[ $project == sdk/* ]]; then\n\
                       touch \"$2/Koke.Agent.Sdk.\"{{dll,xml,pdb,deps.json}}\n\
                     else\n\
                       : >\"$2/Koke.Policy.Launcher.dll\"\n\
                     fi\n\
                   fi\n\
                   shift\n\
                 done\n\
                 exit 0\n",
                calls = self.artifacts.path("dotnet-calls").display(),
                fails = self.artifacts.path("dotnet-fails").display(),
                nuget = self.answers.nuget.display(),
            ),
            0o755,
        );
        write(
            &self.bin.join("git"),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >>'{}'\nexit 1\n",
                self.artifacts.path("git-calls").display()
            ),
            0o755,
        );
    }

    /// Puts first in `PATH` a `systemd-run` that notes each call in `systemd-run-calls`. One
    /// that `answers` answers the cap's check and runs the command of a scope (what follows
    /// `--`) itself; one that does not fails, as without a user manager (and stops its
    /// caller at its fourth call, so that a loop ends).
    fn systemd_run(&self, answers: bool) {
        let calls = self.artifacts.path("systemd-run-calls");
        let body = if answers {
            "while (($#)); do [[ $1 == -- ]] && { shift; exec \"$@\"; }; shift; done\nexit 0\n"
        } else {
            "(($(wc -l <\"$calls\") < 4)) || kill -KILL $PPID\nexit 1\n"
        };
        write(
            &self.bin.join("systemd-run"),
            &format!(
                "#!/bin/bash\ncalls='{}'\nprintf '%s\\n' \"$*\" >>\"$calls\"\n{body}",
                calls.display()
            ),
            0o755,
        );
    }

    /// Puts first in `PATH` a `program` that runs the system's one (which prints what it
    /// prints) and then fails (1) when its arguments (as `$*`, one line) or `$PWD` hold the
    /// text of the variable `var`: as a `find` fails on a directory it cannot read part of
    /// (`chmod` would not do it for a test run as root). With `var` unset or empty it is the
    /// system's.
    fn failing(&self, program: &str, var: &str) {
        write(
            &self.bin.join(program),
            &format!(
                "#!/bin/bash\n'{real}' \"$@\"\nstatus=$?\nmark=${{{var}-}}\n\
                 [[ -n $mark && ( \"$*\" == *\"$mark\"* || $PWD == *\"$mark\"* ) ]] && exit 1\n\
                 exit \"$status\"\n",
                real = system_program(program).display()
            ),
            0o755,
        );
    }

    /// kokewm or kokectl as `build` makes it (for [`TARGET`]).
    fn built(&self, binary: &str) -> PathBuf {
        self.system(&format!("cargo/{TARGET}/session/{binary}"))
    }

    /// The script with `args` under the umask 077, from the test's artifacts (not the
    /// repository): the stand-ins first in `PATH`, the home and the XDG directories the
    /// test's own, the memory cap held, and the variables a caller's environment could hold
    /// that the script must not pass on (`RUSTC_WRAPPER`, `CARGO_BUILD_RUSTC_WRAPPER`,
    /// `RUSTC_WORKSPACE_WRAPPER`, `CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER`, a `CARGO_TARGET_DIR`
    /// of its own, a display).
    fn command(&self, args: &[&str]) -> Command {
        self.command_under(None, args)
    }

    /// [`Self::command`] started by the program `wrapper` (`wrapper -- bash ...`), when given.
    fn command_under(&self, wrapper: Option<&str>, args: &[&str]) -> Command {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![self.bin.clone()];
        paths.extend(std::env::split_paths(&path));
        let mut command = match wrapper {
            Some(wrapper) => {
                let mut command = fixture_command(wrapper, &[]);
                command.arg("--").arg("bash");
                command
            }
            None => fixture_command("bash", &[]),
        };
        command
            .arg("-c")
            .arg("umask 077 && exec \"$@\"")
            .arg("bash")
            .arg(self.root.join(SCRIPT))
            .args(args)
            .env("PATH", std::env::join_paths(paths).unwrap())
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("XDG_DATA_HOME", self.home.join(".local/share"))
            .env("XDG_STATE_HOME", self.home.join(".local/state"))
            .env("XDG_CACHE_HOME", self.home.join(".cache"))
            .env("XDG_CONFIG_DIRS", self.artifacts.path("system/etc/xdg"))
            .env("XDG_DATA_DIRS", self.artifacts.path("system/usr/share"))
            .env("KOKEWM_CAPPED", "test")
            .env("RUSTC_WRAPPER", "sccache")
            .env("CARGO_BUILD_RUSTC_WRAPPER", "sccache")
            .env("RUSTC_WORKSPACE_WRAPPER", "sccache")
            .env("CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER", "sccache")
            .env("CARGO_TARGET_DIR", self.artifacts.path("callers-target"))
            .env("DISPLAY", ":99")
            .env("WAYLAND_DISPLAY", "wayland-99")
            .current_dir(self.artifacts.dir());
        command
    }

    /// The script with `args` and the variables `vars` over [`Self::command`]'s: its exit
    /// code, standard output and standard error (also kept as the artifact `runs/<name>`).
    fn run(&self, name: &str, args: &[&str], vars: &[(&str, &OsStr)]) -> (Option<i32>, String) {
        let out = output(self.command(args).envs(vars.iter().copied()));
        let text = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        self.artifacts
            .write(&format!("{}/{name}", Self::RUNS), &text);
        (out.status.code(), text)
    }

    /// `build` with [`ID`]: it passed.
    fn build(&self) {
        let (code, text) = self.run("build", &["build"], &[("KOKEWM_BUILD_ID", OsStr::new(ID))]);
        assert_eq!(code, Some(0), "{text}");
    }

    fn notes(&self, name: &str) -> Vec<String> {
        fs::read_to_string(self.artifacts.path(name))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn cargo_calls(&self) -> Vec<String> {
        self.notes("cargo-calls")
    }

    fn dotnet_calls(&self) -> Vec<String> {
        self.notes("dotnet-calls")
    }

    fn git_calls(&self) -> Vec<String> {
        self.notes("git-calls")
    }

    /// Every path of the test's artifacts but the runs' outputs and `dest` (links not
    /// followed): what an install into `dest` must leave as it is (the repository with its
    /// `target/`, the home, the XDG directories, the stand-ins' notes).
    fn outside(&self, dest: &str) -> Vec<(PathBuf, Entry)> {
        snapshot(self.artifacts.dir(), &[Self::RUNS, dest])
    }

    fn system(&self, path: &str) -> PathBuf {
        self.root.join("target/system").join(path)
    }
}

/// `build` refuses a missing `KOKEWM_BUILD_ID`, an empty one and one kokewm would not take
/// (trial::records: 1 to 128 bytes, each printable ASCII and no space) with 2, before it
/// builds or writes anything; it takes one of 128 such bytes.
#[test]
fn the_build_refuses_a_missing_or_malformed_build_id() {
    let tree = Tree::new("system_install_build_id");
    let before = tree.outside("dest");
    let long = "x".repeat(129);
    let mut wrong = Vec::new();
    for (case, id) in [
        None,
        Some(""),
        Some("has space"),
        Some("has\ttab"),
        Some("new\nline"),
        Some("nön-ascii"),
        Some("del\u{7f}"),
        Some(long.as_str()),
    ]
    .into_iter()
    .enumerate()
    {
        let vars: Vec<(&str, &OsStr)> = id
            .iter()
            .map(|id| ("KOKEWM_BUILD_ID", OsStr::new(id)))
            .collect();

        let (code, text) = tree.run(&format!("build-{case}"), &["build"], &vars);

        if code != Some(2) || !text.contains("KOKEWM_BUILD_ID") {
            wrong.push(format!("{id:?}: {code:?} {text}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(
        tree.outside("dest"),
        before,
        "a refused build wrote something"
    );
    assert!(tree.cargo_calls().is_empty(), "{:?}", tree.cargo_calls());
    assert!(tree.dotnet_calls().is_empty(), "{:?}", tree.dotnet_calls());

    let longest = "x".repeat(128);
    let (code, text) = tree.run(
        "build-128",
        &["build"],
        &[("KOKEWM_BUILD_ID", OsStr::new(&longest))],
    );
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(read(&tree.system("BUILD")), format!("{longest}\n"));
}

/// `build` (a package's `build()`, offline) compiles kokewm and kokectl from the tree without
/// git: the session profile, frozen, for the notices bundle's triple (the `--target` of its
/// `cargo tree`), with the build ID and the install paths built in, into the tree's
/// `target/system/cargo` whatever the caller's `CARGO_TARGET_DIR`, without the caller's
/// `RUSTC_WRAPPER`, `CARGO_BUILD_RUSTC_WRAPPER`, `RUSTC_WORKSPACE_WRAPPER` and
/// `CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER`. It stages the skel and the policy host into
/// `target/system/stage` offline (an empty feed, the NuGet cache of the tree's own, the
/// temporary directory `target/tmp`, no display), bundles the notices into
/// `target/system/licenses` (`scripts/license-bundle.sh`: cargo asked from the tree with the
/// build's target directory and no wrapper, the NuGet cache the restore filled, pkg-config
/// asked for the SPA headers' directory) and writes `target/system/BUILD` with the ID.
#[test]
fn the_build_compiles_the_session_profile_with_the_install_paths_offline() {
    let tree = Tree::new("system_install_build");

    tree.build();

    let root = tree.root.display();
    let calls = tree.cargo_calls();
    assert_eq!(
        calls,
        [format!(
            "build --frozen --profile session --target {TARGET} -p kokewm -p kokectl\
             |KOKEWM_BUILD_ID={ID}|KOKEWM_DATADIR=/usr/share/kokewm|KOKEWM_LIBDIR=/usr/lib/kokewm\
             |CARGO_TARGET_DIR={root}/target/system/cargo|RUSTC_WRAPPER=unset\
             |CARGO_BUILD_RUSTC_WRAPPER=unset|RUSTC_WORKSPACE_WRAPPER=unset\
             |CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER=unset|KOKEWM_CAPPED=test|PWD={root}"
        )]
    );
    assert_eq!(
        target_of(&calls[0]),
        target_of(TREE_CALL),
        "the build's triple is not the bundle's"
    );
    let calls = tree.dotnet_calls();
    assert_eq!(calls.len(), 4, "{calls:?}");
    for (call, verb) in calls[..2].iter().zip(["restore", "publish"]) {
        assert!(
            call.starts_with(&format!("{verb} sdk/Koke.Agent.Sdk/Koke.Agent.Sdk.csproj ")),
            "{call}"
        );
    }
    assert!(
        calls[2].starts_with(&format!(
            "restore {LAUNCHER_PROJECT} --source target/policy-host/empty-feed "
        )),
        "{calls:?}"
    );
    assert!(
        calls[3].starts_with(&format!("publish {LAUNCHER_PROJECT} ")),
        "{calls:?}"
    );
    for call in &calls {
        assert!(
            call.ends_with(&format!(
                "|NUGET_PACKAGES={root}/target/system/nuget\
                 |DOTNET_CLI_HOME={root}/target/system/dotnet-home|TMPDIR={root}/target/tmp\
                 |DISPLAY=unset|WAYLAND_DISPLAY=unset|feeds="
            )),
            "{call}"
        );
    }
    assert!(tree.git_calls().is_empty(), "{:?}", tree.git_calls());
    assert!(!tree.root.join(".git").exists());
    assert_eq!(read(&tree.system("BUILD")), format!("{ID}\n"));
    let stage = tree.system("stage/usr");
    assert_eq!(
        read(&stage.join("lib/kokewm/policy/BUILD")),
        format!("{ID}\n")
    );
    assert!(
        stage
            .join("lib/kokewm/policy/Koke.Policy.Launcher.dll")
            .is_file()
    );
    for (file, text, _) in SKEL {
        assert_eq!(read(&stage.join("share/kokewm/skel").join(file)), text);
    }
    assert!(read(&tree.built("kokewm")).contains(ID));
    let queried = format!(
        "|CARGO_TARGET_DIR={root}/target/system/cargo|RUSTC_WRAPPER=unset\
         |CARGO_BUILD_RUSTC_WRAPPER=unset|RUSTC_WORKSPACE_WRAPPER=unset\
         |CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER=unset|PWD={root}"
    );
    assert_eq!(
        tree.notes("cargo-queries"),
        [
            format!("{METADATA_CALL}{queried}"),
            format!("{TREE_CALL}{queried}")
        ]
    );
    let licenses = tree.system("licenses");
    for file in [
        "bundle/README.txt".to_owned(),
        format!("bundle/crates/{ONE_CRATE}/LICENSE-MIT"),
        format!("bundle/nuget/{ONE_NUGET}/LICENSE.txt"),
        "bundle/rust-std/COPYRIGHT-library.html".to_owned(),
        format!("bundle/{SPA_HOLDERS}"),
        "license-expressions.txt".to_owned(),
        "license-symbols.txt".to_owned(),
    ] {
        assert!(licenses.join(&file).is_file(), "{file}");
    }
    assert_eq!(tree.notes("pkg-config-calls"), [SPA_CALL]);
    assert!(!tree.system("licenses.next").exists());
}

/// `build` bundles the notices into `target/system/licenses.next` (a former one, left by a
/// failed build, is removed first) and swaps it in for the former bundle only once it is
/// whole: nothing of a former bundle or a former `licenses.next` is left.
#[test]
fn the_build_swaps_in_a_whole_bundle() {
    let tree = Tree::new("system_install_bundle_swap");
    tree.build();
    write(
        &tree.system("licenses/bundle/crates/gone-1.0.0/LICENSE"),
        "a former crate's\n",
        0o644,
    );
    write(&tree.system("licenses.next/stale.txt"), "left\n", 0o644);

    tree.build();

    assert!(!tree.system("licenses.next").exists());
    assert!(!tree.system("licenses/bundle/crates/gone-1.0.0").exists());
    assert!(
        tree.system(&format!("licenses/bundle/crates/{ONE_CRATE}/LICENSE-MIT"))
            .is_file()
    );
}

/// `build` writes `target/system/BUILD` last: a build that fails (cargo, the policy host's
/// publish), whose kokewm does not name the ID, or that leaves out kokewm or kokectl (said
/// to be missing, not taken for another build's) leaves none, also when an earlier build
/// left one.
#[test]
fn the_build_writes_its_build_file_last() {
    let tree = Tree::new("system_install_build_last");
    tree.build();
    let mut wrong = Vec::new();
    for (case, mark, text) in [
        ("cargo-fails", "cargo-fails", ""),
        ("publish-fails", "dotnet-fails", ""),
        ("other-binary", "cargo-names", "another-build"),
        ("no-kokectl", "cargo-skips", "kokectl"),
        ("no-kokewm", "cargo-skips", "kokewm"),
    ] {
        fs::write(tree.artifacts.path(mark), text).unwrap();

        let (code, out) = tree.run(case, &["build"], &[("KOKEWM_BUILD_ID", OsStr::new(ID))]);

        fs::remove_file(tree.artifacts.path(mark)).unwrap();
        if code == Some(0) || tree.system("BUILD").exists() {
            wrong.push(format!("{case}: {code:?}, BUILD there: {out}"));
        }
        let missing = format!("session/{text}) is not there");
        if mark == "cargo-skips" && (!out.contains(&missing) || out.contains("does not name")) {
            wrong.push(format!("{case}: not said to be missing: {out}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");

    // A notice of kokeWM's own that its index does not name: the bundle fails.
    let stray = tree.root.join("data/licenses/kokewm/stray.txt");
    write(&stray, "not in the index\n", 0o644);
    let (code, out) = tree.run(
        "bundle-fails",
        &["build"],
        &[("KOKEWM_BUILD_ID", OsStr::new(ID))],
    );
    fs::remove_file(&stray).unwrap();
    assert!(
        code != Some(0) && !tree.system("BUILD").exists(),
        "{code:?}: {out}"
    );
    assert!(out.contains("stray.txt"), "{out}");

    tree.build();
    assert_eq!(read(&tree.system("BUILD")), format!("{ID}\n"));
}

#[test]
fn native_aarch64_build_bundles_and_installs_the_same_target() {
    let tree = Tree::new("system_install_aarch64");
    let target = "aarch64-unknown-linux-gnu";
    tree.native_arch("aarch64");
    tree.build();
    assert_eq!(read(&tree.system("TARGET")).trim(), target);
    assert!(tree.cargo_calls()[0].contains(&format!("--target {target} ")));
    let queries = tree.notes("cargo-queries");
    assert!(
        queries
            .iter()
            .any(|query| query.contains(&format!("--target {target} ")))
    );
    assert!(
        queries
            .iter()
            .any(|query| query.contains(&format!("--filter-platform {target}|")))
    );

    let dest = tree.artifacts.path("dest-arm64");
    let (status, text) = tree.run("install-arm64", &["install", dest.to_str().unwrap()], &[]);
    assert_eq!(status, Some(0), "{text}");
    assert_eq!(
        read(&dest.join("usr/bin/kokewm")),
        read(&tree.system(&format!("cargo/{target}/session/kokewm"))),
    );

    tree.native_arch("x86_64");
    let dest = tree.artifacts.path("dest-wrong-arch");
    let (status, text) = tree.run(
        "install-wrong-arch",
        &["install", dest.to_str().unwrap()],
        &[],
    );
    assert_ne!(status, Some(0), "{text}");
    assert!(
        text.contains("was not built for x86_64-unknown-linux-gnu"),
        "{text}"
    );
    assert!(!dest.join("usr").exists());
}

/// `build` compiles for the notices bundle's triple (the `--target` of its `cargo tree`)
/// whatever the caller's `CARGO_BUILD_TARGET` (as a `build.target` of cargo's configuration)
/// says, and `build` and `install` read kokewm and kokectl where cargo puts them for that
/// triple: binaries an earlier build left in `target/system/cargo/session/`, naming the ID or
/// a longer one that holds it, are neither taken for the build's nor installed.
#[test]
fn the_build_and_the_install_keep_to_the_bundles_target() {
    let tree = Tree::new("system_install_target");
    let mut wrong = Vec::new();
    for (case, left) in [
        ("clean", None),
        ("same-id", Some(ID.to_owned())),
        ("longer-id", Some(format!("{ID}0"))),
    ] {
        let left = left.map(|id| format!("#!/bin/sh\n# left by an earlier build as {id}\n"));
        if let Some(text) = &left {
            for binary in ["kokewm", "kokectl"] {
                write(
                    &tree.system(&format!("cargo/session/{binary}")),
                    text,
                    0o755,
                );
            }
        }
        let _ = fs::remove_file(tree.artifacts.path("cargo-calls"));
        let _ = fs::remove_file(tree.artifacts.path("cargo-queries"));

        let (code, text) = tree.run(
            &format!("build-{case}"),
            &["build"],
            &[
                ("KOKEWM_BUILD_ID", OsStr::new(ID)),
                (
                    "CARGO_BUILD_TARGET",
                    OsStr::new("aarch64-unknown-linux-gnu"),
                ),
            ],
        );

        if code != Some(0) {
            wrong.push(format!("{case}: the build: {code:?} {text}"));
            continue;
        }
        let built = tree
            .cargo_calls()
            .iter()
            .find(|call| call.starts_with("build "))
            .and_then(|call| target_of(call));
        let queried = tree
            .notes("cargo-queries")
            .iter()
            .find(|query| query.starts_with("tree "))
            .and_then(|query| target_of(query));
        if built.as_deref() != Some(TARGET) || built != queried {
            wrong.push(format!(
                "{case}: built for {built:?}, the bundle for {queried:?}"
            ));
        }
        let dest = tree.artifacts.path(&format!("dest-{case}"));
        let (code, text) = tree.run(
            &format!("install-{case}"),
            &["install", dest.to_str().unwrap()],
            &[],
        );
        if code != Some(0) {
            wrong.push(format!("{case}: the install: {code:?} {text}"));
            continue;
        }
        for binary in ["kokewm", "kokectl"] {
            let installed = fs::read_to_string(dest.join("usr/bin").join(binary)).ok();
            let fresh = fs::read_to_string(tree.built(binary)).ok();
            if installed.is_none()
                || installed != fresh
                || installed == left
                || !installed.as_deref().unwrap_or_default().contains(ID)
            {
                wrong.push(format!(
                    "{case}: usr/bin/{binary} is {installed:?}, the build's {fresh:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// `fetch` and `build` cap themselves as the installer's build is capped (16G, 2h); without a
/// systemd user manager (a chroot's or a container's build) each runs once, uncapped.
#[test]
fn fetch_and_build_cap_themselves_and_run_once_without_a_user_manager() {
    let tree = Tree::new("system_install_capped");
    tree.systemd_run(true);
    let script = tree.root.join(SCRIPT);
    for step in ["fetch", "build"] {
        let _ = fs::remove_file(tree.artifacts.path("systemd-run-calls"));
        let out = output(
            tree.command(&[step])
                .env_remove("KOKEWM_CAPPED")
                .env("KOKEWM_BUILD_ID", ID),
        );

        assert!(out.status.success(), "{step}: {out:?}");
        let calls = tree.notes("systemd-run-calls");
        assert_eq!(calls.len(), 2, "{step}: {calls:?}");
        assert!(
            calls[1].contains("-p MemoryMax=16G")
                && calls[1].contains(&format!(
                    "timeout --kill-after=30s 2h {} {step}",
                    script.display()
                )),
            "{step}: {calls:?}"
        );
    }
    let cargo = tree.cargo_calls();
    assert_eq!(cargo.len(), 2, "{cargo:?}");
    assert!(
        cargo.iter().all(|c| c.contains("|KOKEWM_CAPPED=16G|")),
        "{cargo:?}"
    );

    tree.systemd_run(false);
    let _ = fs::remove_file(tree.system("BUILD"));
    for (step, verb) in [("fetch", "fetch "), ("build", "build ")] {
        let _ = fs::remove_file(tree.artifacts.path("systemd-run-calls"));
        let _ = fs::remove_file(tree.artifacts.path("cargo-calls"));
        let out = output(
            tree.command(&[step])
                .env_remove("KOKEWM_CAPPED")
                .env("KOKEWM_BUILD_ID", ID),
        );

        assert!(out.status.success(), "{step}: {out:?}");
        assert_eq!(
            tree.notes("systemd-run-calls"),
            ["--user --scope --quiet true"],
            "{step}"
        );
        let cargo = tree.cargo_calls();
        assert_eq!(cargo.len(), 1, "{step}: {cargo:?}");
        assert!(
            cargo[0].starts_with(verb) && cargo[0].contains("|KOKEWM_CAPPED=none|"),
            "{step}: {cargo:?}"
        );
    }
    assert_eq!(read(&tree.system("BUILD")), format!("{ID}\n"));
}

/// `fetch` (a package's `prepare()`, online) fetches the crates of the lock and restores the
/// policy host's (Koke.Policy.Launcher's) packages from nuget.org alone, locked, with NuGet's
/// audit off and without the caller's feeds; `build`'s offline restore and publish then see
/// the same NuGet cache and .NET home: the tree's own, or the caller's when it gives them.
#[test]
fn fetch_restores_the_launchers_packages_into_the_cache_build_reads() {
    let tree = Tree::new("system_install_fetch");
    let feed = tree.artifacts.path("feed");
    let vars: Vec<(&str, &OsStr)> = FEED_VARS
        .iter()
        .map(|name| (*name, feed.as_os_str()))
        .collect();

    let (code, text) = tree.run("fetch", &["fetch"], &vars);

    assert_eq!(code, Some(0), "{text}");
    let cargo = tree.cargo_calls();
    assert_eq!(cargo.len(), 1, "{cargo:?}");
    assert!(cargo[0].starts_with("fetch --locked|"), "{cargo:?}");
    let root = tree.root.display();
    let places = format!(
        "|NUGET_PACKAGES={root}/target/system/nuget|DOTNET_CLI_HOME={root}/target/system/dotnet-home"
    );
    assert_eq!(
        tree.dotnet_calls(),
        [format!(
            "restore {LAUNCHER_PROJECT} --configfile policy/nuget.config --locked-mode \
             --disable-build-servers -p:NuGetAudit=false{places}|TMPDIR={root}/target/tmp\
             |DISPLAY=unset|WAYLAND_DISPLAY=unset|feeds="
        )]
    );

    tree.build();
    let calls = tree.dotnet_calls();
    assert_eq!(calls.len(), 5, "{calls:?}");
    assert!(calls.iter().all(|c| c.contains(&places)), "{calls:?}");

    let cache = tree.artifacts.path("callers-nuget");
    let home = tree.artifacts.path("callers-dotnet-home");
    let _ = fs::remove_file(tree.artifacts.path("dotnet-calls"));
    for step in ["fetch", "build"] {
        let (code, text) = tree.run(
            &format!("{step}-callers"),
            &[step],
            &[
                ("KOKEWM_BUILD_ID", OsStr::new(ID)),
                ("NUGET_PACKAGES", cache.as_os_str()),
                ("DOTNET_CLI_HOME", home.as_os_str()),
            ],
        );
        assert_eq!(code, Some(0), "{step}: {text}");
    }
    let calls = tree.dotnet_calls();
    let callers = format!(
        "|NUGET_PACKAGES={}|DOTNET_CLI_HOME={}|",
        cache.display(),
        home.display()
    );
    assert_eq!(calls.len(), 5, "{calls:?}");
    assert!(calls.iter().all(|c| c.contains(&callers)), "{calls:?}");
}

/// The files of the build's notices bundle (`target/system/licenses/bundle`), relative to it.
fn bundle_files(tree: &Tree) -> Vec<String> {
    let bundle = tree.system("licenses/bundle");
    snapshot(&bundle, &[])
        .into_iter()
        .filter(|(_, entry)| matches!(entry, Entry::File(..)))
        .map(|(path, _)| path.to_str().unwrap().to_owned())
        .collect()
}

/// The paths `install` makes under DESTDIR with the license directory `license`: the files
/// with their modes, and the directories.
fn package_layout(tree: &Tree, license: &str) -> (Vec<(String, u32)>, BTreeSet<String>) {
    let mut files: Vec<(String, u32)> = PACKAGE_FILES
        .iter()
        .map(|(path, _, mode)| ((*path).to_owned(), *mode))
        .collect();
    files.extend(
        bundle_files(tree)
            .into_iter()
            .map(|file| (format!("usr/share/licenses/{license}/{file}"), 0o644)),
    );
    files.extend(
        SKEL.iter()
            .map(|(file, _, mode)| (format!("usr/share/kokewm/skel/{file}"), *mode)),
    );
    files.extend(
        POLICY_FILES
            .iter()
            .map(|file| (format!("usr/lib/kokewm/policy/{file}"), 0o644)),
    );
    files.extend(
        SKILLS
            .iter()
            .map(|(file, _, mode)| (format!("usr/share/kokewm/skills/{file}"), *mode)),
    );
    files.extend(
        AGENT_SDK_FILES
            .iter()
            .map(|file| (format!("usr/lib/kokewm/agent-sdk/{file}"), 0o644)),
    );
    files.sort();
    let mut dirs = BTreeSet::new();
    for (file, _) in &files {
        let mut parent = Path::new(file).parent();
        while let Some(dir) = parent.filter(|d| !d.as_os_str().is_empty()) {
            dirs.insert(dir.to_str().unwrap().to_owned());
            parent = dir.parent();
        }
    }
    (files, dirs)
}

/// Whether `dest` holds the package as `install` lays it out with the license directory
/// `license`: what is wrong, else nothing.
fn package_mismatches(tree: &Tree, dest: &Path, license: &str) -> Vec<String> {
    let (files, dirs) = package_layout(tree, license);
    let mut wrong = Vec::new();
    let mut seen_files = Vec::new();
    let mut seen_dirs = BTreeSet::new();
    for (path, entry) in snapshot(dest, &[]) {
        let path = path.to_str().unwrap().to_owned();
        match entry {
            Entry::Dir(0o755) => {
                seen_dirs.insert(path);
            }
            Entry::File(mode, _) => seen_files.push((path, mode)),
            other => wrong.push(format!("{path}: {other:?}")),
        }
    }
    seen_files.sort();
    if seen_files != files {
        wrong.push(format!("files {seen_files:#?}, not {files:#?}"));
    }
    if seen_dirs != dirs {
        wrong.push(format!("directories {seen_dirs:#?}, not {dirs:#?}"));
    }
    for (path, source, _) in PACKAGE_FILES {
        let Some(source) = source else { continue };
        if fs::read(dest.join(path)).ok() != fs::read(workspace().join(source)).ok() {
            wrong.push(format!("{path} is not {source}"));
        }
    }
    let licenses = dest.join("usr/share/licenses").join(license);
    for file in bundle_files(tree) {
        let bundled = tree.system("licenses/bundle").join(&file);
        if fs::read(licenses.join(&file)).ok() != fs::read(&bundled).ok() {
            wrong.push(format!("{file} is not the bundle's"));
        }
    }
    for file in [
        "README.txt".to_owned(),
        format!("crates/{ONE_CRATE}/LICENSE-MIT"),
        format!("nuget/{ONE_NUGET}/LICENSE.txt"),
        "rust-std/COPYRIGHT-library.html".to_owned(),
        "kokewm/wlroots.txt".to_owned(),
    ] {
        if !licenses.join(&file).is_file() {
            wrong.push(format!("the license directory has no {file}"));
        }
    }
    for file in OLD_LICENSE_FILES {
        if licenses.join(file).exists() {
            wrong.push(format!("the license directory still has {file}"));
        }
    }
    for bin in ["kokewm", "kokectl"] {
        let text = fs::read_to_string(dest.join("usr/bin").join(bin)).unwrap_or_default();
        if !text.contains(ID) || text != read(&tree.built(bin)) {
            wrong.push(format!("usr/bin/{bin} is not the build's: {text:?}"));
        }
    }
    for (file, text, _) in SKEL {
        let path = format!("usr/share/kokewm/skel/{file}");
        if fs::read_to_string(dest.join(&path)).ok().as_deref() != Some(text) {
            wrong.push(format!("{path} is not the skel's"));
        }
    }
    for (file, text, _) in SKILLS {
        let path = format!("usr/share/kokewm/skills/{file}");
        if fs::read_to_string(dest.join(&path)).ok().as_deref() != Some(text) {
            wrong.push(format!("{path} is not the skill's"));
        }
    }
    let build = fs::read_to_string(dest.join("usr/lib/kokewm/policy/BUILD")).unwrap_or_default();
    if build != format!("{ID}\n") {
        wrong.push(format!("the policy host's BUILD is {build:?}"));
    }
    if fs::read_to_string(dest.join(ENTRY)).ok() != Some(expected_entry()) {
        wrong.push(format!(
            "{ENTRY} is not the template with the package's values"
        ));
    }
    wrong
}

/// `install DESTDIR` (a package's `package()`) lays the build out under `DESTDIR/usr` alone,
/// with directories 755, files 644, and the three programs and the staged files that are
/// executable (the skel's hook, 0700 in the stage) 755, under the umask 077 (also when the
/// build made its files under it): the binaries, the launcher, the skel and the
/// policy host from the stage, GDM's entry, the portals' configuration, the man page, the
/// three completions and the notices bundle, in `usr/share/licenses/kokewm/` with no exec
/// bit (also of a bundle file that has one), without the three license files it installed
/// before. It is not refused as root (fakeroot, as makepkg runs `package()`).
#[test]
fn the_install_lays_the_package_out_under_destdir_usr_with_its_modes() {
    let tree = Tree::new("system_install_layout");
    tree.build();
    let dest = tree.artifacts.path("dest");
    fs::create_dir(&dest).unwrap();
    let marked = tree.system(&format!("licenses/bundle/crates/{ONE_CRATE}/LICENSE-MIT"));
    fs::set_permissions(&marked, fs::Permissions::from_mode(0o755)).unwrap();

    let (code, text) = tree.run("install", &["install", dest.to_str().unwrap()], &[]);

    assert_eq!(code, Some(0), "{text}");
    let wrong = package_mismatches(&tree, &dest, "kokewm");
    assert!(wrong.is_empty(), "{wrong:#?}");

    let fakeroot = "/usr/bin/fakeroot";
    if Path::new(fakeroot).exists() {
        let dest = tree.artifacts.path("dest-fakeroot");
        let out =
            output(&mut tree.command_under(Some(fakeroot), &["install", dest.to_str().unwrap()]));
        assert!(out.status.success(), "under fakeroot: {out:?}");
        assert!(dest.join("usr/bin/kokewm").is_file(), "under fakeroot");
    }
}

/// `install` writes nothing outside DESTDIR (the repository and its `target/`, the home,
/// the XDG directories) and runs neither cargo nor dotnet (nor git).
#[test]
fn the_install_writes_nothing_outside_destdir_and_builds_nothing() {
    let tree = Tree::new("system_install_outside");
    tree.build();
    let dest = tree.artifacts.path("dest");
    let before = tree.outside("dest");
    let calls = (tree.cargo_calls(), tree.dotnet_calls());

    let (code, text) = tree.run("install", &["install", dest.to_str().unwrap()], &[]);

    assert_eq!(code, Some(0), "{text}");
    assert_eq!(
        tree.outside("dest"),
        before,
        "the install wrote outside DESTDIR"
    );
    assert_eq!((tree.cargo_calls(), tree.dotnet_calls()), calls);
    assert!(tree.git_calls().is_empty(), "{:?}", tree.git_calls());
    assert!(dest.join("usr/bin/kokewm").is_file());
}

/// `install` refuses (2) a DESTDIR that is missing, empty or relative, or that resolves to `/`
/// (`//`, `/.`, `/tmp/..`, a link to `/`), before it writes anything; the same build installs
/// into a DESTDIR of its own.
#[test]
fn the_install_refuses_a_destdir_that_is_missing_relative_or_the_root() {
    let tree = Tree::new("system_install_destdir");
    tree.build();
    let link = tree.artifacts.path("root-link");
    symlink("/", &link).unwrap();
    let before = tree.outside("dest");
    let mut wrong = Vec::new();
    for (case, args) in [
        vec!["install"],
        vec!["install", ""],
        vec!["install", "dest"],
        vec!["install", "./dest"],
        vec!["install", "//"],
        vec!["install", "/."],
        vec!["install", "/tmp/.."],
        vec!["install", link.to_str().unwrap()],
    ]
    .into_iter()
    .enumerate()
    {
        let (code, text) = tree.run(&format!("install-{case}"), &args, &[]);

        if code != Some(2) {
            wrong.push(format!("{args:?}: {code:?} {text}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(
        tree.outside("dest"),
        before,
        "a refused install wrote something"
    );
    assert!(!tree.artifacts.path("dest").exists());

    let dest = tree.artifacts.path("dest");
    let (code, text) = tree.run("install", &["install", dest.to_str().unwrap()], &[]);
    assert_eq!(code, Some(0), "{text}");
}

/// `install` refuses (2) a DESTDIR that holds `usr` already, before it writes anything: a
/// link to a directory elsewhere (the package would land there, outside DESTDIR), a link to
/// nothing, and the `usr` of an earlier install (its files would stay beside the new ones).
/// DESTDIR must be fresh, as makepkg's `$pkgdir` is.
#[test]
fn the_install_refuses_a_destdir_that_holds_usr_already() {
    let tree = Tree::new("system_install_fresh_destdir");
    tree.build();
    let elsewhere = tree.artifacts.path("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let nowhere = tree.artifacts.path("nowhere");
    let linked = tree.artifacts.path("dest-linked");
    fs::create_dir(&linked).unwrap();
    symlink(&elsewhere, linked.join("usr")).unwrap();
    let dangling = tree.artifacts.path("dest-dangling");
    fs::create_dir(&dangling).unwrap();
    symlink(&nowhere, dangling.join("usr")).unwrap();
    let installed = tree.artifacts.path("dest-installed");
    let (code, text) = tree.run(
        "install-first",
        &["install", installed.to_str().unwrap()],
        &[],
    );
    assert_eq!(code, Some(0), "{text}");
    let before = snapshot(tree.artifacts.dir(), &[Tree::RUNS]);
    let mut wrong = Vec::new();
    for (case, dest) in [
        ("linked", &linked),
        ("dangling", &dangling),
        ("again", &installed),
    ] {
        let (code, text) = tree.run(
            &format!("install-{case}"),
            &["install", dest.to_str().unwrap()],
            &[],
        );

        if code != Some(2) || !text.contains("fresh DESTDIR") {
            wrong.push(format!("{case}: {code:?} {text}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(
        snapshot(tree.artifacts.dir(), &[Tree::RUNS]),
        before,
        "a refused install wrote something"
    );
    assert!(snapshot(&elsewhere, &[]).is_empty());
    assert!(!nowhere.exists());
}

/// `install` refuses a tree that `build` has not built (no `target/system/BUILD`), whose
/// staged policy host or kokewm is not of the ID in `target/system/BUILD`, whose notices
/// bundle is not there, or whose notices bundle, staged skel or staged policy host holds
/// what is neither a file nor a directory (a link), and writes nothing then; once the build
/// is whole again it installs.
#[test]
fn the_install_refuses_a_tree_that_is_not_built_or_not_of_its_build() {
    let tree = Tree::new("system_install_unbuilt");
    let dest = tree.artifacts.path("dest");
    let install = |name: &str| {
        let (code, text) = tree.run(name, &["install", dest.to_str().unwrap()], &[]);
        let written = snapshot(&dest, &[]);
        // An install that should have been refused does not leave its usr to the next case.
        let _ = fs::remove_dir_all(&dest);
        (code, text, written)
    };

    let (code, text, written) = install("install-unbuilt");
    assert!(code.is_some_and(|c| c != 0), "{code:?} {text}");
    assert!(written.is_empty(), "{written:?}");

    tree.build();
    let policy_build = tree.system("stage/usr/lib/kokewm/policy/BUILD");
    let kokewm = tree.built("kokewm");
    let build = tree.system("BUILD");
    let mut wrong = Vec::new();
    for (case, file) in [
        ("stage", &policy_build),
        ("binary", &kokewm),
        ("build", &build),
    ] {
        let kept = fs::read(file).unwrap();
        fs::write(file, "another-build\n").unwrap();

        let (code, text, written) = install(&format!("install-{case}"));

        fs::write(file, kept).unwrap();
        if !code.is_some_and(|c| c != 0) || !written.is_empty() {
            wrong.push(format!("{case}: {code:?}, wrote {written:?}: {text}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    let bundle = tree.system("licenses/bundle");
    let away = tree.system("licenses/bundle-away");
    fs::rename(&bundle, &away).unwrap();
    let (code, text, written) = install("install-no-bundle");
    fs::rename(&away, &bundle).unwrap();
    assert!(
        code.is_some_and(|c| c != 0) && written.is_empty() && text.contains("notices"),
        "{code:?}, wrote {written:?}: {text}"
    );
    let mut wrong = Vec::new();
    for (case, dir, to) in [
        (
            "bundle",
            bundle.join(format!("crates/{ONE_CRATE}")),
            "LICENSE-MIT",
        ),
        (
            "skel",
            tree.system("stage/usr/share/kokewm/skel"),
            "skel.toml",
        ),
        (
            "policy",
            tree.system("stage/usr/lib/kokewm/policy"),
            "BUILD",
        ),
        (
            "skills",
            tree.system("stage/usr/share/kokewm/skills/kokewm-computer-use"),
            "SKILL.md",
        ),
        (
            "agent-sdk",
            tree.system("stage/usr/lib/kokewm/agent-sdk"),
            "Koke.Agent.Sdk.dll",
        ),
    ] {
        let link = dir.join("a-link");
        symlink(to, &link).unwrap();

        let (code, text, written) = install(&format!("install-link-in-{case}"));

        fs::remove_file(&link).unwrap();
        if code != Some(1)
            || !written.is_empty()
            || !text.contains("neither a file nor a directory")
        {
            wrong.push(format!("{case}: {code:?}, wrote {written:?}: {text}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    let (code, text, _) = install("install");
    assert_eq!(code, Some(0), "{text}");
}

/// `install` fails (1) when what it copies cannot be read whole: a `find` that fails as it
/// scans the notices bundle and the staged trees for what is neither a file nor a directory,
/// or a `sed` that fails as it fills GDM's entry (both before anything is written), and a
/// `find` that fails as it lists the skel, the policy host or the bundle to copy them. The
/// stand-ins print all that the system's `find` and `sed` print, and only then fail.
#[test]
fn the_install_fails_when_it_cannot_read_what_it_copies_whole() {
    let tree = Tree::new("system_install_unreadable");
    tree.build();
    tree.failing("find", "FIND_FAILS_ON");
    tree.failing("sed", "SED_FAILS_ON");
    let mut wrong = Vec::new();
    for (case, var, mark, said, writes) in [
        ("scan", "FIND_FAILS_ON", "-quit", "cannot scan", false),
        (
            "skel",
            "FIND_FAILS_ON",
            "kokewm/skel -mindepth",
            "cannot list target/system/stage/usr/share/kokewm/skel",
            true,
        ),
        (
            "policy",
            "FIND_FAILS_ON",
            "kokewm/policy -mindepth",
            "cannot list target/system/stage/usr/lib/kokewm/policy",
            true,
        ),
        (
            "bundle",
            "FIND_FAILS_ON",
            "licenses/bundle -mindepth",
            "cannot list target/system/licenses/bundle",
            true,
        ),
        (
            "entry",
            "SED_FAILS_ON",
            "kokewm.desktop.in",
            "cannot fill GDM's entry",
            false,
        ),
    ] {
        let dest = tree.artifacts.path(&format!("dest-{case}"));

        let (code, text) = tree.run(
            &format!("install-{case}"),
            &["install", dest.to_str().unwrap()],
            &[(var, OsStr::new(mark))],
        );

        let written = snapshot(&dest, &[]);
        if code != Some(1) || !text.contains(said) || (!writes && !written.is_empty()) {
            wrong.push(format!("{case}: {code:?}, wrote {written:?}: {text}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");

    let dest = tree.artifacts.path("dest");
    let (code, text) = tree.run("install", &["install", dest.to_str().unwrap()], &[]);
    assert_eq!(code, Some(0), "{text}");
    let wrong = package_mismatches(&tree, &dest, "kokewm");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// GDM's entry of the package is the template filled with the package's values (the
/// launcher `/usr/bin/kokewm-session`, the name kokeWM and the package's comment): no
/// placeholder is left, it names no home, no path of the build's tree and nothing of the
/// development install's (its installer, `~/.local`, a prefix's `current/bin`), and
/// `desktop-file-validate` (when installed) finds nothing but GDM's own key.
#[test]
fn the_installed_session_entry_is_the_template_with_the_packages_values() {
    let tree = Tree::new("system_install_entry");
    tree.build();
    let dest = tree.artifacts.path("dest");

    let (code, text) = tree.run("install", &["install", dest.to_str().unwrap()], &[]);

    assert_eq!(code, Some(0), "{text}");
    let entry = read(&dest.join(ENTRY));
    assert_eq!(entry, expected_entry());
    assert!(!entry.contains('@'), "{entry}");
    assert!(!entry.contains("/home"), "{entry}");
    assert!(!entry.contains(tree.root.to_str().unwrap()), "{entry}");
    for dev in ["install-session", "~/.local", "current/bin"] {
        assert!(!entry.contains(dev), "{dev}: {entry}");
    }
    for line in [
        "Exec=/usr/bin/kokewm-session".to_owned(),
        format!("Name={ENTRY_NAME}"),
        format!("Comment={ENTRY_COMMENT}"),
    ] {
        assert!(entry.lines().any(|l| l == line), "{line}: {entry}");
    }
    if Path::new("/usr/bin/desktop-file-validate").exists() {
        // DesktopNames is GDM's key (the session's XDG_CURRENT_DESKTOP), as in every entry
        // of /usr/share/wayland-sessions/; the validator knows only the specification's.
        let out = output(fixture_command("desktop-file-validate", &[]).arg(dest.join(ENTRY)));
        let text = String::from_utf8_lossy(&out.stdout);
        let other: Vec<&str> = text
            .lines()
            .filter(|l| !l.contains("key \"DesktopNames\" in group \"Desktop Entry\""))
            .collect();
        assert!(other.is_empty(), "{out:?}");
    }
}

/// The installed launcher (`usr/bin/kokewm-session` under DESTDIR, as a package's
/// `/usr/bin/kokewm-session`) prints the package's session: its version is the build's ID (as
/// the policy host's `BUILD` names it), its kokewm the installed one, its data and library
/// directories `usr/share/kokewm` and `usr/lib/kokewm` beside it; with `usr/bin` in the middle
/// of `PATH` (as `/usr/bin` is in a session's) it leaves `PATH` as it is, and without it there
/// it puts `usr/bin` first.
#[test]
fn the_installed_launcher_prints_the_packages_session() {
    let tree = Tree::new("system_install_launcher");
    tree.build();
    let dest = tree.artifacts.path("dest");
    let (code, text) = tree.run("install", &["install", dest.to_str().unwrap()], &[]);
    assert_eq!(code, Some(0), "{text}");
    let usr = dest.join("usr").display().to_string();
    let stand_ins = tree.bin.display().to_string();
    let system = std::env::var("PATH").unwrap_or_default();
    let print = |name: &str, path: &str| {
        let out = output(
            fixture_command(dest.join("usr/bin/kokewm-session"), &[])
                .arg("--print")
                .env("PATH", path)
                .env("HOME", &tree.home)
                .env("XDG_CONFIG_HOME", tree.home.join(".config"))
                .env("XDG_DATA_HOME", tree.home.join(".local/share"))
                .env("XDG_STATE_HOME", tree.home.join(".local/state"))
                .env("XDG_CACHE_HOME", tree.home.join(".cache"))
                .env("XDG_CONFIG_DIRS", tree.artifacts.path("system/etc/xdg"))
                .env("XDG_DATA_DIRS", tree.artifacts.path("system/usr/share"))
                .env(
                    PORTAL_OWN_DIRS_VAR,
                    std::env::join_paths(portal_own_dirs(&tree.artifacts)).unwrap(),
                )
                .current_dir(&tree.home),
        );
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        tree.artifacts.write(
            &format!("{}/{name}", Tree::RUNS),
            format!("{text}\n{}", String::from_utf8_lossy(&out.stderr)),
        );
        assert_eq!(out.status.code(), Some(0), "{name}: {text}");
        let command = text
            .lines()
            .find_map(|l| l.strip_prefix("command: "))
            .unwrap_or_else(|| panic!("{name}: no command: {text}"))
            .to_owned();
        (text, command)
    };

    let (text, command) = print("print-in-path", &format!("{stand_ins}:{usr}/bin:{system}"));

    assert!(
        text.lines().any(|l| l == format!("version {ID} ({usr})")),
        "{text}"
    );
    let words: Vec<&str> = command.split_whitespace().collect();
    assert_eq!(words[0], format!("{usr}/bin/kokewm"), "{command}");
    assert!(
        command.ends_with(&format!(
            " {usr}/bin/kokewm --backend tty --config-dir {home}/.config/kokewm --state-dir \
             {home}/.local/state/kokewm --cache-dir {home}/.cache/kokewm --data-dir \
             {usr}/share/kokewm --lib-dir {usr}/lib/kokewm --census-check",
            home = tree.home.display()
        )),
        "{command}"
    );
    assert!(!words.iter().any(|w| w.starts_with("PATH=")), "{command}");

    let (_, command) = print("print-not-in-path", &format!("{stand_ins}:{system}"));
    assert!(
        command.contains(&format!(" PATH={usr}/bin:{stand_ins}:")),
        "{command}"
    );
}

/// `install DESTDIR LICENSE_NAME` puts the notices bundle in `usr/share/licenses/LICENSE_NAME/`
/// (a PKGBUILD gives `$pkgname`); a name that is empty, `.` or `..`, holds a `/` or starts with
/// `-` or `.` is refused (2) before anything is written.
#[test]
fn the_install_names_the_license_directory_after_its_argument() {
    let tree = Tree::new("system_install_license");
    tree.build();
    let dest = tree.artifacts.path("dest");
    let dest_arg = dest.to_str().unwrap();
    let before = tree.outside("dest");
    let mut wrong = Vec::new();
    for (case, name) in ["", ".", "..", "a/b", "../x", "-x", ".x"]
        .into_iter()
        .enumerate()
    {
        let (code, text) = tree.run(
            &format!("install-{case}"),
            &["install", dest_arg, name],
            &[],
        );

        if code != Some(2) {
            wrong.push(format!("{name:?}: {code:?} {text}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(
        tree.outside("dest"),
        before,
        "a refused install wrote something"
    );
    assert!(!dest.exists());

    let (code, text) = tree.run("install", &["install", dest_arg, "kokewm-git"], &[]);

    assert_eq!(code, Some(0), "{text}");
    let wrong = package_mismatches(&tree, &dest, "kokewm-git");
    assert!(wrong.is_empty(), "{wrong:#?}");
}
