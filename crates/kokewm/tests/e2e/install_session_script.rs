// SPDX-License-Identifier: GPL-3.0-or-later
//! `scripts/install-session.sh` (J-5225, `docs/daily-use.md`) driven from tests, in a git
//! repository of its own: it builds a commit in a worktree of its own with a stand-in
//! `cargo` (which notes each call and makes binaries that name the build ID), stages the
//! data and the C# policy host with the repository's `stage.sh` and a stand-in `dotnet`,
//! and installs into a prefix in the test's artifacts. Its memory cap is held already
//! (`KOKEWM_CAPPED`): nothing reaches systemd, the user's home or `/usr`, and the XDG
//! directories it reads and writes are the test's own whatever the gate's environment says
//! (xdg-desktop-portal's own two too, through the scripts' seam [`PORTAL_OWN_DIRS_VAR`]).
//! Every command of the tests starts from none of the caller's variables but [`KEPT`]
//! ([`fixture_command`]); the test of that rule runs its own binary again, with variables
//! of a caller's, as the install's caller.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::Duration;

use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;

use crate::artifacts::Artifacts;
use crate::deadline::Deadline;

const INSTALLER: &str = "scripts/install-session.sh";
const LAUNCHER: &str = "scripts/kokewm-session.sh";
/// U4's session script, the third that looks for the portals' configuration.
const U4: &str = "scripts/u4-session.sh";
const TEMPLATE: &str = "data/session/kokewm.desktop.in";
const PORTALS: &str = "data/kokewm-portals.conf";
/// kokeWM's own backend, as xdg-desktop-portal is told of it, and where it looks for that in
/// the user's data directory.
const BACKEND: &str = "data/kokewm.portal";
const BACKEND_LINK: &str = ".local/share/xdg-desktop-portal/portals/kokewm.portal";
/// What the installer runs from the repository and from the commit's tree.
const COPIED: [&str; 9] = [
    INSTALLER,
    LAUNCHER,
    TEMPLATE,
    PORTALS,
    BACKEND,
    "scripts/tty-run.sh",
    "scripts/policy-host.sh",
    "scripts/stage.sh",
    "scripts/capped.sh",
];
/// The skel of the test's repository, as `data/skel`.
const SKEL: [(&str, &str); 2] = [
    ("skel.toml", "sdk_api = 1\n"),
    ("config.toml", "#[power]\n"),
];
/// GDM's entry of the development install, which only the user's sudo line writes: under
/// `/usr/local/share`, beside a package's `/usr/share/wayland-sessions/kokewm.desktop`.
const SYSTEM_ENTRY: &str = "/usr/local/share/wayland-sessions/kokewm-dev.desktop";
/// Where the development install's entry was before it moved, which a package's now takes.
const OLD_SYSTEM_ENTRY: &str = "/usr/share/wayland-sessions/kokewm.desktop";
/// The development install's name and comment in GDM's list.
const ENTRY_NAME: &str = "kokeWM (dev)";
const ENTRY_COMMENT: &str =
    "kokeWM, a floating Wayland compositor (the development install of scripts/install-session.sh)";
/// The scripts' seam for xdg-desktop-portal's own two directories of portals' configuration
/// (its SYSCONFDIR's, then its DATADIR's, `:` between them), which it reads whatever the XDG
/// variables say: the tests give the scripts directories of their own there, so that a
/// `kokewm-portals.conf` of the host's (a package's) hides nothing from them.
pub(crate) const PORTAL_OWN_DIRS_VAR: &str = "KOKEWM_PORTAL_OWN_DIRS";
/// The policy host's project, whose packages the installer restores.
const DOTNET_PROJECT: &str = "policy/Koke.Policy.Launcher/Koke.Policy.Launcher.csproj";
/// The variables through which a restore would take NuGet feeds or fallback folders of the
/// caller's, as a caller could set them: MSBuild's properties (read from the environment), in
/// other cases too (their names ignore case; `RESTOREADDITIONALPROJECTSOURCES` is the one
/// with an `I`, which a Turkish locale's case folding would miss), and NuGet's own
/// `NUGET_FALLBACK_PACKAGES` (W8-R4#8, W9#5).
pub(crate) const FEED_VARS: [&str; 9] = [
    "RestoreSources",
    "RestoreAdditionalProjectSources",
    "RestoreFallbackFolders",
    "RESTORESOURCES",
    "RESTOREADDITIONALPROJECTSOURCES",
    "RestoreAdditionalProjectFallbackFolders",
    "RESTOREADDITIONALPROJECTFALLBACKFOLDERS",
    "restoreAdditionalProjectFallbackFoldersExcludes",
    "NUGET_FALLBACK_PACKAGES",
];
/// The caller's variables the tests' commands keep: nothing else of a gate's environment
/// (such as the `GIT_INDEX_FILE` of a gate a git hook started, or a `BASH_ENV`) reaches them.
const KEPT: [&str; 2] = ["PATH", "LANG"];

/// xdg-desktop-portal's own two directories as a test gives them to the scripts
/// ([`PORTAL_OWN_DIRS_VAR`]): in its artifacts, its SYSCONFDIR's, then its DATADIR's.
pub(crate) fn portal_own_dirs(artifacts: &Artifacts) -> [PathBuf; 2] {
    [
        artifacts.path("portal-own/etc/xdg-desktop-portal"),
        artifacts.path("portal-own/usr/share/xdg-desktop-portal"),
    ]
}

/// `program` with the caller's [`KEPT`] variables alone, the caller's being `parent` over the
/// test process's own.
pub(crate) fn fixture_command(program: impl AsRef<OsStr>, parent: &[(&str, &OsStr)]) -> Command {
    let mut command = Command::new(program);
    command.env_clear();
    for key in KEPT {
        let value = match parent.iter().rev().find(|(name, _)| *name == key) {
            Some((_, given)) => Some(given.to_os_string()),
            None => std::env::var_os(key),
        };
        if let Some(value) = value {
            command.env(key, value);
        }
    }
    command
}

/// The workspace root.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn output(command: &mut Command) -> Output {
    command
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

/// A repository with the installer, the launcher, the template, the scripts they run and a
/// skel, committed; stand-ins for `cargo` and `dotnet` first in `PATH`; a home, a prefix
/// and the system's XDG directories in the test's artifacts.
struct Repo {
    artifacts: Artifacts,
    root: PathBuf,
    bin: PathBuf,
    home: PathBuf,
    prefix: PathBuf,
    /// The installer's `XDG_CONFIG_DIRS`.
    config_dirs: PathBuf,
    /// The installer's `XDG_DATA_DIRS`, as the XDG default's two.
    data_dirs: [PathBuf; 2],
    /// xdg-desktop-portal's own two directories as the installer gets them.
    portal_own_dirs: [PathBuf; 2],
}

impl Repo {
    fn new(test: &str) -> Self {
        let artifacts = Artifacts::new(test);
        let root = artifacts.path("repo");
        for file in COPIED {
            let to = root.join(file);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::copy(workspace().join(file), &to)
                .unwrap_or_else(|e| panic!("cannot copy {file}: {e}"));
        }
        for (file, text) in SKEL {
            write(&root.join("data/skel").join(file), text, 0o644);
        }
        write(
            &root.join("data/skills/kokewm-computer-use/SKILL.md"),
            "# Skill\n",
            0o644,
        );
        let repo = Self {
            bin: artifacts.path("bin"),
            home: artifacts.path("home"),
            prefix: artifacts.path("home/.local/opt/kokewm"),
            config_dirs: artifacts.path("system/etc/xdg"),
            data_dirs: [
                artifacts.path("system/usr/local/share"),
                artifacts.path("system/usr/share"),
            ],
            portal_own_dirs: portal_own_dirs(&artifacts),
            artifacts,
            root,
        };
        fs::create_dir_all(&repo.home).unwrap();
        repo.stand_ins();
        repo.git(&["init", "-q"]);
        fs::write(repo.root.join(".git/info/exclude"), "target/\n").unwrap();
        repo.git(&["add", "-A"]);
        repo.git(&["commit", "-q", "-m", "the scripts"]);
        repo
    }

    /// `cargo` notes its directory, arguments and the variables that matter in
    /// `cargo-calls`, fails when `cargo-fails` is there, and otherwise makes kokewm and
    /// kokectl in `$CARGO_TARGET_DIR/session/`, each naming `$KOKEWM_BUILD_ID`. When
    /// `cargo-slow` is there, it first notes its tree's commit in `cargo-heads`, makes
    /// `cargo-started`, waits up to 10 s for `cargo-go` and notes the commit again. `dotnet`
    /// publishes the policy host (an empty dll) into `--output`. `pacman` notes its arguments
    /// in `pacman-calls` and answers as pacman does for a file no package owns, but when
    /// `pacman-owner` is there: then it prints that (a package's name) and succeeds, as
    /// `pacman -Qqo` for an owned file (so that the host's packages decide nothing).
    fn stand_ins(&self) {
        write(
            &self.bin.join("cargo"),
            &format!(
                "#!/bin/bash\n\
                 echo \"$PWD|$*|KOKEWM_BUILD_ID=$KOKEWM_BUILD_ID|CARGO_TARGET_DIR=$CARGO_TARGET_DIR\
                 |RUSTC_WRAPPER=${{RUSTC_WRAPPER-unset}}\" >>'{calls}'\n\
                 [[ -e '{fails}' ]] && exit 101\n\
                 if [[ -e '{slow}' ]]; then\n\
                   git rev-parse HEAD >>'{heads}'\n\
                   : >'{started}'\n\
                   for _ in $(seq 200); do [[ -e '{go}' ]] && break; sleep 0.05; done\n\
                   git rev-parse HEAD >>'{heads}'\n\
                 fi\n\
                 out=$CARGO_TARGET_DIR/session\nmkdir -p \"$out\"\n\
                 for b in kokewm kokectl; do\n\
                   printf '#!/bin/sh\\n# not %s, built as %s\\n' \"$b\" \"$KOKEWM_BUILD_ID\" >\"$out/$b\"\n\
                   chmod 755 \"$out/$b\"\n\
                 done\n",
                calls = self.artifacts.path("cargo-calls").display(),
                fails = self.artifacts.path("cargo-fails").display(),
                slow = self.artifacts.path("cargo-slow").display(),
                heads = self.artifacts.path("cargo-heads").display(),
                started = self.artifacts.path("cargo-started").display(),
                go = self.artifacts.path("cargo-go").display(),
            ),
            0o755,
        );
        write(
            &self.bin.join("dotnet"),
            "#!/bin/bash\nwhile (($#)); do [[ $1 == --output ]] && touch \"$2/Koke.Policy.Launcher.dll\" \
             \"$2/Koke.Agent.Sdk.dll\" \"$2/Koke.Agent.Sdk.xml\"; \
             shift; done\n",
            0o755,
        );
        write(
            &self.bin.join("pacman"),
            &format!(
                "#!/bin/bash\nprintf '%s\\n' \"$*\" >>'{calls}'\n\
                 [[ -e '{owner}' ]] && exec cat '{owner}'\n\
                 echo \"error: No package owns ${{*: -1}}\" >&2\nexit 1\n",
                calls = self.artifacts.path("pacman-calls").display(),
                owner = self.artifacts.path("pacman-owner").display(),
            ),
            0o755,
        );
    }

    /// The arguments of each call of the stand-in `pacman`, in order.
    fn pacman_calls(&self) -> Vec<String> {
        fs::read_to_string(self.artifacts.path("pacman-calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Commits a placeholder of the policy host's project, so that the installer restores
    /// its packages, and puts first in `PATH` a `dotnet` that notes each call in
    /// `dotnet-calls` (`ARGS|parent=COMM|lock=held or free|packages=DIR|feeds=NAMES`: its
    /// parent's name, whether the build lock is held, `NUGET_PACKAGES` (`unset` without
    /// one), the [`FEED_VARS`] it sees) and publishes as the default stand-in does. A restore
    /// from the local cache (`--source`) fails with `cache_error` (an MSBuild diagnostic)
    /// until an online one (no `--source`) made `dotnet-restored`.
    fn restoring_dotnet(&self, cache_error: &str) {
        self.restoring_dotnet_with(cache_error, 1);
    }

    /// [`Self::restoring_dotnet`] whose failing restore from the local cache exits with
    /// `status` (dotnet's own failure is 1; `timeout` gives 124).
    fn restoring_dotnet_with(&self, cache_error: &str, status: u8) {
        write(&self.root.join(DOTNET_PROJECT), "<Project />\n", 0o644);
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "the policy host's project"]);
        write(
            &self.bin.join("dotnet"),
            &format!(
                "#!/bin/bash\n\
                 lock=held\n\
                 flock -n '{lock}' true && lock=free\n\
                 feeds=$({{ compgen -e | grep -i -x -E \
                 'restore(sources|additionalprojectsources|fallbackfolders|additionalprojectfallbackfolders(excludes)?)'; \
                 compgen -e | grep -x NUGET_FALLBACK_PACKAGES; }} | sort | paste -s -d, -)\n\
                 echo \"$*|parent=$(cat /proc/$PPID/comm)|lock=$lock|packages=${{NUGET_PACKAGES-unset}}\
                 |feeds=$feeds\" >>'{calls}'\n\
                 if [[ $1 == restore ]]; then\n\
                   for a; do\n\
                     if [[ $a == --source ]]; then\n\
                       [[ -e '{restored}' ]] && exit 0\n\
                       echo \"$PWD/$2 : {cache_error}\"\n\
                       exit {status}\n\
                     fi\n\
                   done\n\
                   : >'{restored}'\n\
                   exit 0\n\
                 fi\n\
                 while (($#)); do [[ $1 == --output ]] && touch \"$2/Koke.Policy.Launcher.dll\" \
                 \"$2/Koke.Agent.Sdk.dll\" \"$2/Koke.Agent.Sdk.xml\"; shift; done\n",
                lock = self.root.join("target/locks/build.lock").display(),
                calls = self.artifacts.path("dotnet-calls").display(),
                restored = self.artifacts.path("dotnet-restored").display(),
            ),
            0o755,
        );
    }

    /// The calls of [`Self::restoring_dotnet`]'s `dotnet`, in order.
    fn dotnet_calls(&self) -> Vec<String> {
        fs::read_to_string(self.artifacts.path("dotnet-calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn git(&self, args: &[&str]) -> String {
        let out = output(
            fixture_command("git", &[])
                .env("HOME", &self.home)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_SYSTEM", "/dev/null")
                .args([
                    "-c",
                    "user.name=e2e",
                    "-c",
                    "user.email=e2e@localhost",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .current_dir(&self.root),
        );
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// Commits `text` as the skel's `config.toml`: the new commit.
    fn commit(&self, text: &str) -> String {
        write(&self.root.join("data/skel/config.toml"), text, 0o644);
        self.git(&["commit", "-q", "-a", "-m", text]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"])
    }

    /// The build ID of the repository's tree as it is now (`tty-run.sh --build-id`).
    fn build_id(&self) -> String {
        let out = output(
            fixture_command(self.root.join("scripts/tty-run.sh"), &[])
                .arg("--build-id")
                .env("HOME", &self.home)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_SYSTEM", "/dev/null")
                .current_dir(&self.root),
        );
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// The installer into `prefix` with `args`, started from the caller's variables `parent`
    /// (as a gate's environment would give them) as [`fixture_command`] keeps them: the
    /// stand-ins first in `PATH`, and the home and the XDG directories the test's own
    /// whatever `parent` says.
    fn installer(&self, parent: &[(&str, &OsStr)], prefix: &Path, args: &[&str]) -> Command {
        self.installer_in(&self.root, parent, prefix, args)
    }

    /// [`Self::installer`] as the checkout `checkout` of the repository (the main one or a
    /// linked worktree) has it, started there.
    fn installer_in(
        &self,
        checkout: &Path,
        parent: &[(&str, &OsStr)],
        prefix: &Path,
        args: &[&str],
    ) -> Command {
        let mut command = fixture_command(checkout.join(INSTALLER), parent);
        command.arg("--prefix").arg(prefix).args(args);
        self.as_the_test_starts(&mut command, checkout);
        command
    }

    /// The installer sourced, its functions then redefined by the shell `stub`, and its `main`
    /// run into the test's prefix with `args`, from the repository, as [`Self::installer`]
    /// starts it.
    fn stubbed_installer(&self, stub: &str, args: &[&str]) -> Command {
        let mut command = fixture_command("bash", &[]);
        command
            .arg("-c")
            .arg(format!(
                "source \"$1\" || exit 99\nshift\n{stub}\nmain \"$@\""
            ))
            .arg("bash")
            .arg(self.root.join(INSTALLER))
            .arg("--prefix")
            .arg(&self.prefix)
            .args(args);
        self.as_the_test_starts(&mut command, &self.root);
        command
    }

    /// Gives `command`, started in `checkout`, the variables the tests start the installer
    /// with: the stand-ins first in `PATH`, and the home and the XDG directories (also
    /// xdg-desktop-portal's own two) the test's own.
    fn as_the_test_starts(&self, command: &mut Command, checkout: &Path) {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![self.bin.clone()];
        paths.extend(std::env::split_paths(&path));
        command
            .env("PATH", std::env::join_paths(paths).unwrap())
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("XDG_DATA_HOME", self.home.join(".local/share"))
            .env("XDG_CONFIG_DIRS", &self.config_dirs)
            .env(
                "XDG_DATA_DIRS",
                std::env::join_paths(&self.data_dirs).unwrap(),
            )
            .env(
                PORTAL_OWN_DIRS_VAR,
                std::env::join_paths(&self.portal_own_dirs).unwrap(),
            )
            .env("KOKEWM_CAPPED", "test")
            .env("RUSTC_WRAPPER", "sccache")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .current_dir(checkout)
            .stdin(Stdio::null());
    }

    /// The installer with `args` (the prefix first): its exit code and output (also kept as
    /// the artifact `name`).
    fn install(&self, name: &str, args: &[&str]) -> (Option<i32>, String) {
        let (code, text, _) = self.install_with(name, args, &[]);
        (code, text)
    }

    /// The installer with `args` and the variables `vars` over the test's own: its exit code,
    /// standard output and standard error (also kept as the artifact `name`).
    fn install_with(
        &self,
        name: &str,
        args: &[&str],
        vars: &[(&str, &OsStr)],
    ) -> (Option<i32>, String, String) {
        let out = output(
            self.installer(&[], &self.prefix, args)
                .envs(vars.iter().copied()),
        );
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let errors = String::from_utf8_lossy(&out.stderr).into_owned();
        self.artifacts.write(name, format!("{text}\n{errors}"));
        (out.status.code(), text, errors)
    }

    /// The version a link of the prefix points at (`versions/<ID>`, relative), or none.
    fn link(&self, name: &str) -> Option<String> {
        let target = fs::read_link(self.prefix.join(name)).ok()?;
        let target = target.to_str().unwrap();
        Some(
            target
                .strip_prefix("versions/")
                .unwrap_or_else(|| panic!("{name} -> {target}: not versions/<ID>"))
                .to_owned(),
        )
    }

    /// The versions installed, by name.
    fn versions(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.prefix.join("versions"))
            .map(|dir| {
                dir.map(|e| e.unwrap().file_name().into_string().unwrap())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    fn cargo_calls(&self) -> Vec<String> {
        fs::read_to_string(self.artifacts.path("cargo-calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Every path under the repository (but git's own) and the home, with its size.
    fn files(&self) -> Vec<(PathBuf, u64)> {
        fn walk(dir: &Path, into: &mut Vec<(PathBuf, u64)>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.ends_with(".git") {
                    continue;
                }
                let meta = fs::symlink_metadata(&path).unwrap();
                into.push((path.clone(), meta.len()));
                if meta.is_dir() {
                    walk(&path, into);
                }
            }
        }
        let mut files = Vec::new();
        walk(&self.root, &mut files);
        walk(&self.home, &mut files);
        files.sort();
        files
    }

    fn launcher_path(&self) -> String {
        format!("{}/current/bin/kokewm-session", self.prefix.display())
    }

    fn entry_path(&self) -> PathBuf {
        self.prefix
            .join("share/wayland-sessions/kokewm-dev.desktop")
    }

    /// The line the user types once (the last of the installer's output).
    fn sudo_line(&self) -> String {
        format!(
            "sudo install -D -m 644 {} {SYSTEM_ENTRY}",
            self.entry_path().display()
        )
    }
}

/// The line that removes the development install's entry from where it was before it moved.
fn rm_line(old: &str) -> String {
    format!("sudo rm -- {old}")
}

/// The entry GDM lists, as the template makes it for the development install's launcher
/// `launcher`.
fn expected_entry(launcher: &str) -> String {
    read(&workspace().join(TEMPLATE))
        .replace("@NAME@", ENTRY_NAME)
        .replace("@COMMENT@", ENTRY_COMMENT)
        .replace("@LAUNCHER@", launcher)
}

/// The committed template names no home and no machine's path; GDM's keys are there: the
/// name, the comment and the launcher (an absolute path) as Exec, which each install fills
/// in (each placeholder once: sed would fill one in a comment too), an application, and
/// XDG_CURRENT_DESKTOP's value as kokeWM's children see it (`app::launch`: kokeWM, which
/// xdg-desktop-portal looks up as `kokewm-portals.conf`). No TryExec: GDM's greeter tests it
/// as its own user, which cannot reach a launcher under the user's 0700 `~/.local`, and would
/// leave kokeWM out of the list.
#[test]
fn the_template_names_gdms_keys_and_no_home() {
    let template = read(&workspace().join(TEMPLATE));
    assert!(!template.contains("/home"), "{template}");
    let keys: Vec<&str> = template
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .collect();
    assert_eq!(
        keys,
        [
            "[Desktop Entry]",
            "Name=@NAME@",
            "Comment=@COMMENT@",
            "Exec=@LAUNCHER@",
            "Type=Application",
            "DesktopNames=kokeWM",
        ]
    );
    for placeholder in ["@NAME@", "@COMMENT@", "@LAUNCHER@"] {
        assert_eq!(template.matches(placeholder).count(), 1, "{placeholder}");
    }
    assert_eq!(template.matches('@').count(), 6, "{template}");
    let launch = read(&workspace().join("crates/kokewm-core/src/app/launch.rs"));
    assert!(
        launch.contains("(\"XDG_CURRENT_DESKTOP\", \"kokeWM\")"),
        "app::launch no longer tells its children XDG_CURRENT_DESKTOP=kokeWM"
    );
}

/// The dry run writes nothing, builds nothing, and says what the install would do: the
/// commit and its build ID (as `tty-run.sh --build-id` names a clean tree of it), the
/// worktree and the build, that the .NET packages may be restored online (but with
/// `--offline`), the version's directory, the switch of `current`, the entry it would
/// write, and the user's sudo line.
#[test]
fn the_dry_run_writes_nothing_and_says_what_it_would_do() {
    let repo = Repo::new("install_session_dry_run");
    repo.restoring_dotnet("error NU1101: Unable to find package Microsoft.Extensions.Hosting.");
    let id = repo.build_id();
    let commit = repo.head();
    let before = repo.files();
    let prefix = repo.prefix.display().to_string();

    let (code, text) = repo.install("dry-run.txt", &["--dry-run"]);

    assert_eq!(code, Some(0), "{text}");
    assert_eq!(repo.files(), before, "the dry run wrote something");
    assert!(repo.cargo_calls().is_empty(), "{:?}", repo.cargo_calls());
    let root = repo.root.display().to_string();
    for line in [
        format!("commit: {commit}"),
        format!("build: {id}"),
        format!("worktree: {root}/target/install-session/tree (detached at {commit})"),
        "cargo build --locked --profile session -p kokewm -p kokectl".to_owned(),
        format!("CARGO_TARGET_DIR={root}/target/install-session/cargo"),
        RESTORE_LINE.to_owned(),
        format!("would install: {prefix}/versions/{id}"),
        format!("would point {prefix}/current at versions/{id}"),
        format!("would write: {prefix}/share/wayland-sessions/kokewm-dev.desktop"),
        format!("  Name={ENTRY_NAME}\n"),
        format!("  Exec={prefix}/current/bin/kokewm-session\n"),
    ] {
        assert!(text.contains(&line), "{line}: {text}");
    }
    assert_eq!(
        text.lines().last(),
        Some(repo.sudo_line().as_str()),
        "{text}"
    );

    let (code, text) = repo.install("dry-run-offline.txt", &["--dry-run", "--offline"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("cargo build --offline --locked"), "{text}");
    assert!(!text.contains("would restore"), "{text}");
    assert_eq!(repo.files(), before, "the dry run wrote something");
    assert!(repo.dotnet_calls().is_empty(), "{:?}", repo.dotnet_calls());
}

/// The dry run's line for the .NET packages of the policy host.
const RESTORE_LINE: &str = "would restore: dotnet restore --locked-mode (online, only when the \
                            local NuGet cache lacks a package)";

/// An install builds the commit in a worktree of its own (the repository's own changes do
/// not reach it), with the session profile and the build ID, stages the data and the
/// policy host from the same tree, installs it as `versions/<ID>`, points `current` at it,
/// writes GDM's entry, and ends with the sudo line.
#[test]
fn an_install_builds_the_commit_and_points_current_at_it() {
    let repo = Repo::new("install_session_install");
    let id = repo.build_id();
    let commit = repo.head();
    write(
        &repo.root.join("data/skel/config.toml"),
        "# an edit\n",
        0o644,
    );
    write(&repo.root.join("untracked.txt"), "x\n", 0o644);

    let (code, text) = repo.install("install.txt", &[]);

    assert_eq!(code, Some(0), "{text}");
    let tree = repo.root.join("target/install-session/tree");
    let calls = repo.cargo_calls();
    assert_eq!(
        calls,
        [format!(
            "{}|build --locked --profile session -p kokewm -p kokectl|\
             KOKEWM_BUILD_ID={id}|CARGO_TARGET_DIR={}|RUSTC_WRAPPER=unset",
            tree.display(),
            repo.root.join("target/install-session/cargo").display()
        )]
    );
    let version = repo.prefix.join("versions").join(&id);
    for bin in ["kokewm", "kokectl", "kokewm-session"] {
        let path = version.join("bin").join(bin);
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755, "{bin}");
    }
    assert!(read(&version.join("bin/kokewm")).contains(&id));
    assert_eq!(
        read(&version.join("bin/kokewm-session")),
        read(&workspace().join(LAUNCHER))
    );
    assert_eq!(
        read(&version.join("share/kokewm/skel/config.toml")),
        "#[power]\n"
    );
    assert!(
        version
            .join("lib/kokewm/policy/Koke.Policy.Launcher.dll")
            .is_file()
    );
    assert_eq!(read(&version.join("lib/kokewm/policy/BUILD")).trim(), id);
    assert_eq!(read(&version.join("BUILD")).trim(), id);
    assert_eq!(read(&version.join("COMMIT")).trim(), commit);
    assert_eq!(repo.link("current"), Some(id.clone()));
    assert_eq!(repo.link("previous"), None);
    assert_eq!(repo.versions(), std::slice::from_ref(&id));
    assert_eq!(
        read(&repo.entry_path()),
        expected_entry(&repo.launcher_path())
    );
    assert!(
        read(&repo.entry_path())
            .lines()
            .any(|l| l == format!("Name={ENTRY_NAME}")),
        "{}",
        read(&repo.entry_path())
    );
    assert!(
        !repo
            .prefix
            .join("share/wayland-sessions/kokewm.desktop")
            .exists(),
        "the entry of the name a package's takes"
    );
    if Path::new("/usr/bin/desktop-file-validate").exists() {
        // DesktopNames is GDM's key (the session's XDG_CURRENT_DESKTOP), as in every entry
        // of /usr/share/wayland-sessions/; the validator knows only the specification's.
        let out = output(fixture_command("desktop-file-validate", &[]).arg(repo.entry_path()));
        let text = String::from_utf8_lossy(&out.stdout);
        let other: Vec<&str> = text
            .lines()
            .filter(|l| !l.contains("key \"DesktopNames\" in group \"Desktop Entry\""))
            .collect();
        assert!(other.is_empty(), "{out:?}");
    }
    assert_eq!(
        text.lines().last(),
        Some(repo.sudo_line().as_str()),
        "{text}"
    );
    assert!(!text.contains("sudo rm"), "{text}");
}

/// `old_dev_entry FILE PREFIX` (the installer sourced) tells the development install's entry
/// from before it moved to `kokewm-dev.desktop`: its Exec line's last word is the prefix's
/// `current/bin/kokewm-session`, as the installer wrote it or as `docs/daily-use.md` has the
/// user wrap it (`env VK_DRIVER_FILES=... LAUNCHER`). A package's Exec, another prefix's (also
/// one that ends as the prefix's does) and no file are not.
#[test]
fn an_entry_from_before_the_move_is_told_by_its_launcher() {
    let artifacts = Artifacts::new("install_session_old_entry");
    let prefix = "/home/u/.local/opt/kokewm";
    let launcher = format!("{prefix}/current/bin/kokewm-session");
    let entry = |exec: &str| {
        format!(
            "[Desktop Entry]\nName=kokeWM\nComment=c\nExec={exec}\nType=Application\n\
             DesktopNames=kokeWM\n"
        )
    };
    let mut wrong = Vec::new();
    for (case, text, old) in [
        ("dev", Some(entry(&launcher)), true),
        (
            "env",
            Some(entry(&format!(
                "env VK_DRIVER_FILES=/usr/share/vulkan/icd.d/radeon_icd.json {launcher}"
            ))),
            true,
        ),
        ("package", Some(entry("/usr/bin/kokewm-session")), false),
        (
            "other-prefix",
            Some(entry(
                "/home/v/.local/opt/kokewm/current/bin/kokewm-session",
            )),
            false,
        ),
        (
            "longer-prefix",
            Some(entry(&format!("/x{launcher}"))),
            false,
        ),
        ("no-file", None, false),
    ] {
        let file = artifacts.path(&format!("{case}.desktop"));
        if let Some(text) = &text {
            write(&file, text, 0o644);
        }

        let out = output(
            fixture_command("bash", &[])
                .arg("-c")
                .arg("source \"$1\" || exit 99\nold_dev_entry \"$2\" \"$3\"")
                .arg("bash")
                .arg(workspace().join(INSTALLER))
                .arg(&file)
                .arg(prefix)
                .stdin(Stdio::null()),
        );

        if out.status.code() != Some(if old { 0 } else { 1 }) {
            wrong.push(format!("{case}: {out:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The installer's step for GDM (`gdm_step OLD NEW`, sourced, here with places of the test's
/// own and the stand-in `pacman`): the install line comes last, but when NEW holds this entry
/// already and OLD none of this install's (then nothing is to be done with sudo); while OLD
/// holds this install's entry from before the move, the line that removes it comes just
/// before the install line, also when NEW holds this entry already. But when a package owns
/// OLD (pacman says so; it is asked only about this install's entry from before the move),
/// that is the package's file overwritten by an older installer's sudo line: no line removes
/// it, the step says to reinstall the package instead, and the install line still comes last.
#[test]
fn the_sudo_step_removes_the_entry_from_before_the_move_first() {
    let repo = Repo::new("install_session_gdm_step");
    let entry = expected_entry(&repo.launcher_path());
    write(&repo.entry_path(), &entry, 0o644);
    let old = repo
        .artifacts
        .path("system/usr/share/wayland-sessions/kokewm.desktop");
    let new = repo
        .artifacts
        .path("system/usr/local/share/wayland-sessions/kokewm-dev.desktop");
    let install = format!(
        "sudo install -D -m 644 {} {}",
        repo.entry_path().display(),
        new.display()
    );
    let nothing = format!(
        "GDM's entry {} is this one already: nothing to do with sudo",
        new.display()
    );
    let rm = rm_line(old.to_str().unwrap());
    let heading = "To list kokeWM (dev) in GDM, type once:";
    let package = "kokewm-git";
    let asked = format!("-Qqo -- {}", old.display());
    let mut wrong = Vec::new();
    for (old_there, new_same, owned) in [
        (false, false, false),
        (false, true, false),
        (true, false, false),
        (true, true, false),
        (false, true, true),
        (true, false, true),
        (true, true, true),
    ] {
        let _ = fs::remove_file(&old);
        let _ = fs::remove_file(repo.artifacts.path("pacman-calls"));
        let _ = fs::remove_file(repo.artifacts.path("pacman-owner"));
        if old_there {
            write(
                &old,
                &format!(
                    "[Desktop Entry]\nName=kokeWM\nExec={}\nType=Application\n",
                    repo.launcher_path()
                ),
                0o644,
            );
        }
        if owned {
            fs::write(repo.artifacts.path("pacman-owner"), format!("{package}\n")).unwrap();
        }
        let other = "[Desktop Entry]\nName=kokeWM (dev)\n";
        write(&new, if new_same { &entry } else { other }, 0o644);
        let mut command = fixture_command("bash", &[]);
        command
            .arg("-c")
            .arg("source \"$1\" || exit 99\nprefix=$2\ngdm_step \"$3\" \"$4\"")
            .arg("bash")
            .arg(repo.root.join(INSTALLER))
            .arg(&repo.prefix)
            .arg(&old)
            .arg(&new);
        repo.as_the_test_starts(&mut command, &repo.root);

        let out = output(&mut command);

        let text = String::from_utf8_lossy(&out.stdout);
        let lines: Vec<&str> = text.lines().collect();
        let tail = match (old_there, new_same, owned) {
            (false, false, _) => vec![install.as_str()],
            (false, true, _) => vec![nothing.as_str()],
            (true, _, false) => vec![rm.as_str(), install.as_str()],
            (true, _, true) => vec![heading, install.as_str()],
        };
        let removes = old_there && !owned;
        let rm_lines = lines.iter().filter(|l| l.contains("rm --")).count();
        let reinstall = lines
            .iter()
            .any(|l| l.contains("reinstall") && l.contains(package));
        let calls = repo.pacman_calls();
        let asked_only: &[String] = if old_there {
            std::slice::from_ref(&asked)
        } else {
            &[]
        };
        if !out.status.success()
            || !lines.ends_with(&tail)
            || rm_lines != usize::from(removes)
            || (old_there && text.contains("nothing to do"))
            || reinstall != (old_there && owned)
            || calls != asked_only
        {
            wrong.push(format!(
                "old {old_there}, same {new_same}, owned {owned}: pacman {calls:?}, {out:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The dry run and the install both end with the line that removes the entry from before the
/// move and then the install line, while `old_dev_entry` (here a stand-in, true for the
/// installer's old place and the prefix alone) finds one there and no package owns it (the
/// stand-in `pacman`, asked about that place, whatever the host's packages own).
#[test]
fn the_dry_run_and_the_install_remove_the_entry_from_before_the_move_first() {
    let repo = Repo::new("install_session_old_entry_steps");
    let calls = repo.artifacts.path("old-entry-calls");
    let prefix = repo.prefix.display().to_string();
    let stub = format!(
        "old_dev_entry() {{ echo \"$*\" >>'{}'; [[ $1 == {OLD_SYSTEM_ENTRY} && $2 == '{prefix}' ]]; }}",
        calls.display()
    );
    let (rm, install) = (rm_line(OLD_SYSTEM_ENTRY), repo.sudo_line());
    for (name, args) in [("dry-run.txt", &["--dry-run"][..]), ("install.txt", &[])] {
        let out = output(&mut repo.stubbed_installer(&stub, args));

        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        repo.artifacts.write(
            name,
            format!("{text}\n{}", String::from_utf8_lossy(&out.stderr)),
        );
        assert_eq!(out.status.code(), Some(0), "{name}: {text}");
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines.ends_with(&[rm.as_str(), install.as_str()]),
            "{name}: {text}"
        );
    }
    let call = format!("{OLD_SYSTEM_ENTRY} {prefix}");
    assert_eq!(read(&calls).lines().collect::<Vec<_>>(), [call.as_str(); 2]);
    let asked = format!("-Qqo -- {OLD_SYSTEM_ENTRY}");
    assert_eq!(repo.pacman_calls(), [asked.as_str(); 2]);
}

/// A second install keeps the first as `previous`; a rollback swaps `current` and
/// `previous` (its dry run changes nothing); an install of a version already there builds
/// nothing and only points `current` at it; `--list` shows the versions.
#[test]
fn a_second_install_keeps_the_first_for_rollback() {
    let repo = Repo::new("install_session_rollback");
    let first = repo.build_id();
    assert_eq!(repo.install("install-1.txt", &[]).0, Some(0));
    let second_commit = repo.commit("# the second\n");
    let second = repo.build_id();
    assert_eq!(repo.install("install-2.txt", &[]).0, Some(0));
    assert_eq!(repo.link("current"), Some(second.clone()));
    assert_eq!(repo.link("previous"), Some(first.clone()));
    assert_eq!(repo.versions(), {
        let mut both = vec![first.clone(), second.clone()];
        both.sort();
        both
    });

    let before = repo.files();
    let (code, text) = repo.install("rollback-dry.txt", &["--rollback", "--dry-run"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains(&format!(
            "would point {}/current at versions/{first}",
            repo.prefix.display()
        )),
        "{text}"
    );
    assert_eq!(repo.files(), before, "the dry run changed something");

    let (code, text) = repo.install("rollback.txt", &["--rollback"]);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(repo.link("current"), Some(first.clone()));
    assert_eq!(repo.link("previous"), Some(second.clone()));
    let (code, _) = repo.install("rollback-again.txt", &["--rollback"]);
    assert_eq!(code, Some(0));
    assert_eq!(repo.link("current"), Some(second.clone()));
    assert_eq!(repo.link("previous"), Some(first.clone()));

    let kokewm = repo
        .prefix
        .join("versions")
        .join(&second)
        .join("bin/kokewm");
    let modified = fs::metadata(&kokewm).unwrap().modified().unwrap();
    let calls = repo.cargo_calls().len();
    let (code, text) = repo.install("again.txt", &["--commit", &second_commit]);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(repo.cargo_calls().len(), calls, "it built again");
    assert_eq!(fs::metadata(&kokewm).unwrap().modified().unwrap(), modified);
    assert_eq!(repo.link("current"), Some(second.clone()));
    assert_eq!(repo.link("previous"), Some(first.clone()));

    let (code, text) = repo.install("list.txt", &["--list"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains(&format!("{second} (current)")), "{text}");
    assert!(text.contains(&format!("{first} (previous)")), "{text}");
}

/// A rollback that waits for an install into the same prefix (the install holds the
/// prefix) goes back from what the install made current: with `current` A and `previous` P
/// when the install of B starts, it ends with `current` A and `previous` B.
#[test]
fn a_rollback_that_waits_for_an_install_goes_back_from_its_version() {
    let repo = Repo::new("install_session_rollback_waits");
    assert_eq!(repo.install("install-p.txt", &[]).0, Some(0));
    repo.commit("# a\n");
    let a = repo.build_id();
    assert_eq!(repo.install("install-a.txt", &[]).0, Some(0));
    repo.commit("# b\n");
    let b = repo.build_id();
    fs::write(repo.artifacts.path("cargo-slow"), "").unwrap();

    let mut install = Spawned::new(
        repo.installer(&[], &repo.prefix, &[])
            .stdout(fs::File::create(repo.artifacts.path("install-b.txt")).unwrap())
            .stderr(fs::File::create(repo.artifacts.path("install-b-errors.txt")).unwrap()),
    );
    let started = Deadline::after(Duration::from_secs(20)).poll(Duration::from_millis(20), || {
        repo.artifacts.path("cargo-started").exists().then_some(())
    });
    assert!(started.is_some(), "the install's build starts");
    let out = repo.artifacts.path("rollback.txt");
    let mut rollback = Spawned::new(
        repo.installer(&[], &repo.prefix, &["--rollback"])
            .stdout(fs::File::create(&out).unwrap())
            .stderr(fs::File::create(repo.artifacts.path("rollback-errors.txt")).unwrap()),
    );
    let waits = Deadline::after(Duration::from_secs(20)).poll(Duration::from_millis(20), || {
        waits_in_flock(rollback.id()).then_some(())
    });
    assert!(
        waits.is_some(),
        "the rollback waits for the prefix: {}",
        read(&out)
    );
    fs::write(repo.artifacts.path("cargo-go"), "").unwrap();

    let deadline = Deadline::after(Duration::from_secs(60));
    let ended = deadline.poll(Duration::from_millis(50), || {
        Some((install.ended()?, rollback.ended()?))
    });
    let (install_status, rollback_status) =
        ended.unwrap_or_else(|| panic!("not both ended within {:?}", deadline.timeout()));
    assert!(install_status.success(), "{install_status:?}");
    assert!(
        rollback_status.success(),
        "{rollback_status:?}: {}",
        read(&out)
    );
    assert_eq!(repo.link("current"), Some(a), "{}", read(&out));
    assert_eq!(repo.link("previous"), Some(b), "{}", read(&out));
}

/// A prefix where P and then A were installed and a rollback to P stopped between its two
/// links: a directory where `previous.new` goes made the second rename fail (exit 1) once
/// `current` pointed at P. The directory is gone again. The repository, P's commit and the
/// IDs of P and A.
fn a_rollback_stopped_half_way(test: &str) -> (Repo, String, String, String) {
    let repo = Repo::new(test);
    let (p_commit, p) = (repo.head(), repo.build_id());
    assert_eq!(repo.install("install-p.txt", &[]).0, Some(0));
    repo.commit("# a\n");
    let a = repo.build_id();
    assert_eq!(repo.install("install-a.txt", &[]).0, Some(0));
    let block = repo.prefix.join("previous.new");
    write(&block.join("keep.txt"), "in the way\n", 0o644);

    let (code, text, errors) = repo.install_with("rollback.txt", &["--rollback"], &[]);

    assert_eq!(code, Some(1), "{text}{errors}");
    assert_eq!(repo.link("current"), Some(p.clone()), "{text}{errors}");
    fs::remove_dir_all(&block).unwrap();
    (repo, p_commit, p, a)
}

/// J-12033's rest (Codex's second half): a switch writes `current` and `previous` by two
/// renames, so it is recorded in the prefix's `.switch` first, and the next install or
/// rollback finishes one that stopped between them before it does anything else. After a
/// rollback from A to P that stopped there (`previous` still P), an install of P, which is
/// complete and only switches, leaves `current` P and `previous` A, and no record.
#[test]
fn a_switch_that_stopped_between_its_links_is_finished_by_the_next_install() {
    let (repo, p_commit, p, a) = a_rollback_stopped_half_way("install_session_switch_finished");
    let calls = repo.cargo_calls().len();

    let (code, text, errors) =
        repo.install_with("install-p-again.txt", &["--commit", &p_commit], &[]);

    assert_eq!(code, Some(0), "{text}{errors}");
    assert_eq!(repo.cargo_calls().len(), calls, "it built again: {text}");
    assert_eq!(repo.link("current"), Some(p), "{text}");
    assert_eq!(repo.link("previous"), Some(a), "{text}");
    assert!(!repo.prefix.join(".switch").exists(), "{text}");
}

/// A rollback asked again after one stopped half-way (from A to P, `previous` still P) only
/// finishes that one, as its record says it was a rollback's: `current` ends at P, where the
/// first call went, with `previous` A, and no record (it does not go back from P again).
#[test]
fn a_rollback_asked_again_after_one_stopped_half_way_only_finishes_it() {
    let (repo, _, p, a) = a_rollback_stopped_half_way("install_session_rollback_again");

    let (code, text, errors) = repo.install_with("rollback-again.txt", &["--rollback"], &[]);

    assert_eq!(code, Some(0), "{text}{errors}");
    let finishing =
        format!("finishing the switch a call left half-done: current {p}, previous {a}");
    assert!(text.contains(&finishing), "{finishing}: {text}");
    assert_eq!(repo.link("current"), Some(p.clone()), "{text}");
    assert_eq!(repo.link("previous"), Some(a), "{text}");
    assert!(!repo.prefix.join(".switch").exists(), "{text}");
    assert!(text.contains(&format!("current: {p}\n")), "{text}");
}

/// A switch recorded with no version for `previous` (made while `current` was no link: a
/// directory put there by hand made its first rename fail) leaves `previous` as it is once
/// it is finished, so the rollback's dry run goes back to P, which `previous` still names,
/// as the rollback itself would.
#[test]
fn the_rollbacks_dry_run_keeps_the_previous_a_switch_from_no_version_leaves() {
    let repo = Repo::new("install_session_switch_from_none");
    let p = repo.build_id();
    assert_eq!(repo.install("install-p.txt", &[]).0, Some(0));
    repo.commit("# a\n");
    let (a_commit, a) = (repo.head(), repo.build_id());
    assert_eq!(repo.install("install-a.txt", &[]).0, Some(0));
    let current = repo.prefix.join("current");
    fs::remove_file(&current).unwrap();
    write(&current.join("keep.txt"), "in the way\n", 0o644);
    let (code, text, errors) =
        repo.install_with("install-a-again.txt", &["--commit", &a_commit], &[]);
    assert_eq!(code, Some(1), "{text}{errors}");
    assert!(repo.prefix.join(".switch").exists(), "{text}{errors}");
    fs::remove_dir_all(&current).unwrap();

    let (code, text) = repo.install("rollback-dry.txt", &["--rollback", "--dry-run"]);

    assert_eq!(code, Some(0), "{text}");
    let prefix = repo.prefix.display();
    for (link, version) in [("current", &p), ("previous", &a)] {
        let would = format!("would point {prefix}/{link} at versions/{version}");
        assert!(text.contains(&would), "{would}: {text}");
    }
}

/// A switch left half-done is said by `--list` and by the dry runs, which go from the links
/// as finishing it would leave them and change nothing: the rollback's would only finish the
/// rollback to P left half-done and go back no further, and an install of P has nothing more
/// to switch.
#[test]
fn the_list_and_the_dry_runs_say_a_switch_left_half_done() {
    let (repo, p_commit, p, a) = a_rollback_stopped_half_way("install_session_switch_said");
    let prefix = repo.prefix.display();
    let said = format!(
        "a switch left half-done is recorded in {prefix}/.switch: the next install or rollback \
         first points current at versions/{p} and previous at versions/{a}"
    );
    let a_rollbacks = "it is a rollback's: a rollback asked again goes back no further";
    let before = repo.files();

    let (code, text) = repo.install("list.txt", &["--list"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains(&said), "{said}: {text}");
    assert!(text.contains(a_rollbacks), "{text}");
    let (code, text) = repo.install("rollback-dry.txt", &["--rollback", "--dry-run"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains(&said), "{said}: {text}");
    let no_further = format!("would go back no further: current {p}, previous {a}");
    assert!(text.contains(&no_further), "{no_further}: {text}");
    assert!(!text.contains("would point"), "{text}");
    let (code, text) = repo.install("install-dry.txt", &["--commit", &p_commit, "--dry-run"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains(&said), "{said}: {text}");
    assert!(text.contains(&format!("current is {p} already")), "{text}");
    assert_eq!(
        repo.files(),
        before,
        "the list or a dry run changed something"
    );
}

/// A switch left half-done whose versions are not both complete any more (A lost its
/// `bin/kokectl`) is not finished: the next install drops the record with a warning and
/// leaves the links as they are.
#[test]
fn a_switch_left_half_done_to_an_incomplete_version_is_dropped_with_a_warning() {
    let (repo, p_commit, p, a) = a_rollback_stopped_half_way("install_session_switch_dropped");
    fs::remove_file(repo.prefix.join("versions").join(&a).join("bin/kokectl")).unwrap();

    let (code, text, errors) =
        repo.install_with("install-p-again.txt", &["--commit", &p_commit], &[]);

    assert_eq!(code, Some(0), "{text}{errors}");
    let warning = format!(
        "install-session: WARN: dropping the switch left half-done in {}/.switch",
        repo.prefix.display()
    );
    assert!(errors.contains(&warning), "{warning}: {errors}");
    assert_eq!(repo.link("current"), Some(p.clone()), "{text}");
    assert_eq!(repo.link("previous"), Some(p), "{text}");
    assert!(!repo.prefix.join(".switch").exists(), "{text}");
}

/// The newest three versions stay (by when each was last made current), and so do
/// `current` and `previous`; the older ones go.
#[test]
fn the_installer_keeps_the_newest_three_versions() {
    let repo = Repo::new("install_session_prune");
    let mut ids = vec![repo.build_id()];
    assert_eq!(repo.install("install-0.txt", &[]).0, Some(0));
    for n in 1..4 {
        repo.commit(&format!("# {n}\n"));
        ids.push(repo.build_id());
        let (code, text) = repo.install(&format!("install-{n}.txt"), &[]);
        assert_eq!(code, Some(0), "{text}");
    }
    let mut kept = ids[1..].to_vec();
    kept.sort();
    assert_eq!(repo.versions(), kept);

    assert_eq!(repo.install("rollback.txt", &["--rollback"]).0, Some(0));
    repo.commit("# 4\n");
    ids.push(repo.build_id());
    assert_eq!(repo.install("install-4.txt", &[]).0, Some(0));
    assert_eq!(repo.link("current"), Some(ids[4].clone()));
    assert_eq!(repo.link("previous"), Some(ids[2].clone()));
    let mut kept = vec![ids[2].clone(), ids[3].clone(), ids[4].clone()];
    kept.sort();
    assert_eq!(repo.versions(), kept);
}

/// A build that fails changes nothing that was installed: `current` stays, and no new or
/// half-made version is left.
#[test]
fn a_failed_build_changes_nothing() {
    let repo = Repo::new("install_session_failed");
    let first = repo.build_id();
    assert_eq!(repo.install("install-1.txt", &[]).0, Some(0));
    let entry = read(&repo.entry_path());
    repo.commit("# the second\n");
    fs::write(repo.artifacts.path("cargo-fails"), "").unwrap();

    let (code, text) = repo.install("install-2.txt", &[]);

    assert_eq!(code, Some(1), "{text}");
    assert_eq!(repo.link("current"), Some(first.clone()));
    assert_eq!(repo.link("previous"), None);
    assert_eq!(repo.versions(), [first]);
    assert_eq!(read(&repo.entry_path()), entry);
}

/// What the installer cannot do safely is refused before anything is written: a prefix
/// that GDM's Exec could not name unquoted, a directory that is not an install's, a commit
/// that is not there or has no launcher; a rollback without a previous version; other
/// arguments.
#[test]
fn the_installer_refuses_what_it_cannot_install_safely() {
    let repo = Repo::new("install_session_refusals");
    write(&repo.home.join("notes/keep.txt"), "mine\n", 0o644);
    let before = repo.files();
    let foreign = repo.home.join("notes").display().to_string();
    let spaced = repo.home.join("my opt").display().to_string();
    for (args, expected) in [
        (vec!["--prefix", spaced.as_str()], 2),
        (vec!["--prefix", foreign.as_str()], 2),
        (vec!["--commit", "no-such-commit"], 2),
        (vec!["--rollback"], 1),
        (vec!["--frobnicate"], 2),
    ] {
        let (code, text) = repo.install("refused.txt", &args);
        assert_eq!(code, Some(expected), "{args:?}: {text}");
        assert_eq!(repo.files(), before, "{args:?} wrote something");
    }
    assert!(repo.cargo_calls().is_empty());

    repo.git(&["rm", "-q", LAUNCHER]);
    repo.git(&["commit", "-q", "-m", "no launcher"]);
    let before = repo.files();
    let (code, text) = repo.install("no-launcher.txt", &[]);
    assert_eq!(code, Some(2), "{text}");
    assert!(repo.cargo_calls().is_empty());
    assert!(!repo.prefix.exists());
    assert_eq!(repo.files(), before);
}

/// The build tree is cleaned only when it is the installer's own: a detached worktree of
/// the repository. A worktree on a branch, or another repository, at `BUILD-DIR/tree` is
/// someone's work: the installer refuses it and leaves its files as they were.
#[test]
fn the_installer_cleans_only_its_own_build_tree() {
    let repo = Repo::new("install_session_foreign_tree");
    let on_branch = repo.artifacts.path("branch-build");
    let tree = on_branch.join("tree");
    fs::create_dir_all(&on_branch).unwrap();
    repo.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "mine",
        tree.to_str().unwrap(),
    ]);
    write(&tree.join("work.txt"), "mine\n", 0o644);
    let other = repo.artifacts.path("other-build");
    let other_tree = other.join("tree");
    fs::create_dir_all(&other_tree).unwrap();
    output(
        fixture_command("git", &[])
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .args(["init", "-q"])
            .current_dir(&other_tree),
    );
    write(&other_tree.join("work.txt"), "mine\n", 0o644);

    for dir in [&on_branch, &other] {
        let (code, text) =
            repo.install("foreign-tree.txt", &["--build-dir", dir.to_str().unwrap()]);
        assert_eq!(code, Some(1), "{}: {text}", dir.display());
        assert_eq!(
            read(&dir.join("tree/work.txt")),
            "mine\n",
            "{}",
            dir.display()
        );
    }
    assert_eq!(read(&tree.join("data/skel/skel.toml")), "sdk_api = 1\n");
    assert!(repo.cargo_calls().is_empty());
    assert_eq!(repo.link("current"), None);
}

/// Two installs into different prefixes share the default build tree: the second waits for
/// the first's build to end before it checks out its own commit there, so that no build
/// compiles another commit's sources under its build ID.
#[test]
fn installs_that_share_a_build_tree_take_turns() {
    let repo = Repo::new("install_session_shared_tree");
    let first = repo.head();
    let first_id = repo.build_id();
    repo.commit("# the second\n");
    let second_id = repo.build_id();
    let other_prefix = repo.artifacts.path("home/other-prefix");
    fs::write(repo.artifacts.path("cargo-slow"), "").unwrap();

    let mut building = repo
        .installer(&[], &repo.prefix, &["--commit", &first])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the first install");
    let started = Deadline::after(Duration::from_secs(20)).poll(Duration::from_millis(20), || {
        repo.artifacts.path("cargo-started").exists().then_some(())
    });
    assert!(started.is_some(), "the first build starts");
    let mut second = repo
        .installer(&[], &other_prefix, &[])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the second install");
    std::thread::sleep(Duration::from_millis(1500));
    fs::write(repo.artifacts.path("cargo-go"), "").unwrap();
    let first_status = building.wait().unwrap();
    let second_status = second.wait().unwrap();

    assert!(first_status.success(), "{first_status:?}");
    assert!(second_status.success(), "{second_status:?}");
    let heads = read(&repo.artifacts.path("cargo-heads"));
    let heads: Vec<&str> = heads.lines().collect();
    assert_eq!(heads.len(), 4, "{heads:?}");
    assert_eq!(heads[0], first, "{heads:?}");
    assert_eq!(
        heads[1], first,
        "the first build's tree changed under it: {heads:?}"
    );
    assert_eq!(repo.link("current"), Some(first_id));
    assert_eq!(
        fs::read_link(other_prefix.join("current")).unwrap(),
        Path::new("versions").join(second_id)
    );
}

/// A command started in a process group of its own, which is killed whole when it is
/// dropped before it was seen to end: a test that fails leaves none of its waits behind.
struct Spawned(Child);

impl Spawned {
    fn new(command: &mut Command) -> Self {
        let child = command
            .process_group(0)
            .spawn()
            .unwrap_or_else(|e| panic!("cannot start {command:?}: {e}"));
        Self(child)
    }

    fn id(&self) -> u32 {
        self.0.id()
    }

    /// How it ended, or none while it runs.
    fn ended(&mut self) -> Option<ExitStatus> {
        self.0.try_wait().expect("the child's status")
    }
}

impl Drop for Spawned {
    fn drop(&mut self) {
        // Not reaped yet, so its group is still its own.
        if let Ok(None) = self.0.try_wait() {
            let group = Pid::from_raw(i32::try_from(self.0.id()).expect("a pid fits in i32"));
            let _ = killpg(group, Signal::SIGKILL);
            let _ = self.0.wait();
        }
    }
}

/// `then` run by a caller that holds the build lock `lock`, as an agent's build does: the
/// caller notes `held` once it holds it, and starts `then` (its program, arguments,
/// variables and directory) only once `go` is there (or after 30 s).
fn holding_the_lock(lock: &Path, held: &Path, go: &Path, then: &Command) -> Command {
    let mut caller = fixture_command("flock", &[]);
    for (key, value) in then.get_envs() {
        if let Some(value) = value {
            caller.env(key, value);
        }
    }
    if let Some(dir) = then.get_current_dir() {
        caller.current_dir(dir);
    }
    caller
        .arg(lock)
        .args(["bash", "-c"])
        .arg(format!(
            ": >'{held}'; for _ in $(seq 600); do [[ -e '{go}' ]] && break; sleep 0.05; done; \
             exec \"$@\"",
            held = held.display(),
            go = go.display(),
        ))
        .arg("caller")
        .arg(then.get_program())
        .args(then.get_args());
    caller
}

/// Whether the process `pid` waits for a lock: a `flock` of its own runs.
fn waits_in_flock(pid: u32) -> bool {
    let parent = pid.to_string();
    fs::read_dir("/proc").is_ok_and(|dir| {
        dir.flatten().any(|entry| {
            // "PID (COMM) STATE PPID ...", where COMM may hold blanks and parentheses.
            fs::read_to_string(entry.path().join("stat")).is_ok_and(|stat| {
                stat.rsplit_once(") ").is_some_and(|(head, tail)| {
                    head.ends_with(" (flock")
                        && tail.split_whitespace().nth(1) == Some(parent.as_str())
                })
            })
        })
    })
}

/// `program` as `PATH` finds it, outside the test's stand-ins.
fn on_path(program: &str) -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|p| p.is_file())
        .unwrap_or_else(|| panic!("no {program} in PATH"))
}

/// A removal of an old version that stops half-way (here a stand-in `rm` that removes the
/// version's `bin/` and then stops, as an interrupted `rm -rf` can) leaves no
/// `versions/<ID>` that looks installed: the version is renamed out of the way first, and
/// the next install sweeps what is left (only hidden removal names in `versions/`; nothing
/// beside it), so an install of that commit builds it again.
#[test]
fn an_interrupted_removal_leaves_no_half_version() {
    let repo = Repo::new("install_session_interrupted_removal");
    let first = repo.head();
    let mut ids = vec![repo.build_id()];
    assert_eq!(repo.install("install-0.txt", &[]).0, Some(0));
    for n in 1..3 {
        repo.commit(&format!("# {n}\n"));
        ids.push(repo.build_id());
        assert_eq!(repo.install(&format!("install-{n}.txt"), &[]).0, Some(0));
    }
    let stop = repo.artifacts.path("rm-stops");
    write(
        &repo.bin.join("rm"),
        &format!(
            "#!/bin/bash\n\
             if [[ -e '{stop}' ]]; then\n\
               for a; do\n\
                 if [[ $a == */versions/* && -d $a/bin ]]; then '{rm}' -rf -- \"$a/bin\"; exit 130; fi\n\
               done\n\
             fi\n\
             exec '{rm}' \"$@\"\n",
            stop = stop.display(),
            rm = on_path("rm").display(),
        ),
        0o755,
    );
    let beside = [
        repo.prefix.join(".mine.removing/keep.txt"),
        repo.home.join(".mine.removing/keep.txt"),
    ];
    for file in &beside {
        write(file, "mine\n", 0o644);
    }
    fs::write(&stop, "").unwrap();
    repo.commit("# 3\n");
    ids.push(repo.build_id());
    let (_, text) = repo.install("install-3-interrupted.txt", &[]);
    assert_eq!(repo.link("current"), Some(ids[3].clone()), "{text}");
    fs::remove_file(&stop).unwrap();
    assert!(
        !repo.prefix.join("versions").join(&ids[0]).exists(),
        "the half-removed version is still versions/{}: {:?}",
        ids[0],
        repo.versions()
    );

    let calls = repo.cargo_calls().len();
    let (code, text) = repo.install("install-0-again.txt", &["--commit", &first]);

    assert_eq!(code, Some(0), "{text}");
    assert_eq!(
        repo.cargo_calls().len(),
        calls + 1,
        "it did not build again"
    );
    assert_eq!(repo.link("current"), Some(ids[0].clone()));
    let version = repo.prefix.join("versions").join(&ids[0]);
    for bin in ["kokewm", "kokectl", "kokewm-session"] {
        assert!(version.join("bin").join(bin).is_file(), "{bin}");
    }
    let mut kept = vec![ids[0].clone(), ids[2].clone(), ids[3].clone()];
    kept.sort();
    assert_eq!(repo.versions(), kept, "leftovers in versions/");
    for file in &beside {
        assert_eq!(read(file), "mine\n", "{}", file.display());
    }
}

/// A version counts as installed only when it is complete: its BUILD names its ID, its
/// policy host's BUILD too, `bin/kokewm`, `bin/kokectl` and `bin/kokewm-session` are
/// executable files, and `share/kokewm/skel` is there. An incomplete one is built again by
/// an install, is no rollback target, and `--list` says so.
#[test]
fn only_a_complete_version_counts_as_installed() {
    let repo = Repo::new("install_session_complete");
    let (first, first_id) = (repo.head(), repo.build_id());
    let second = repo.commit("# the second\n");
    let commits = [first, second];
    let ids = [first_id, repo.build_id()];
    for commit in &commits {
        assert_eq!(
            repo.install("install.txt", &["--commit", commit]).0,
            Some(0)
        );
    }
    let version = |n: usize| repo.prefix.join("versions").join(&ids[n]);

    fs::remove_file(version(0).join("bin/kokectl")).unwrap();
    let (code, text) = repo.install("rollback.txt", &["--rollback"]);
    assert_eq!(code, Some(1), "{text}");
    assert_eq!(repo.link("current"), Some(ids[1].clone()));
    let (code, text) = repo.install("list.txt", &["--list"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains(&format!("{} (previous) (incomplete)", ids[0])),
        "{text}"
    );

    // Each time the version that is not current (previous) is broken, then installed.
    type Break = fn(&Path);
    let breaks: [(&str, Break); 5] = [
        ("no kokectl", |_| {}),
        ("kokewm not executable", |v| {
            fs::set_permissions(v.join("bin/kokewm"), fs::Permissions::from_mode(0o644)).unwrap()
        }),
        ("another BUILD", |v| {
            fs::write(v.join("BUILD"), "another\n").unwrap()
        }),
        ("another policy host", |v| {
            fs::write(v.join("lib/kokewm/policy/BUILD"), "another\n").unwrap()
        }),
        ("no skel", |v| {
            fs::remove_dir_all(v.join("share/kokewm/skel")).unwrap()
        }),
    ];
    for (n, (what, break_it)) in breaks.into_iter().enumerate() {
        let target = n % 2;
        break_it(&version(target));
        let calls = repo.cargo_calls().len();
        let (code, text) = repo.install(&format!("again-{n}.txt"), &["--commit", &commits[target]]);
        assert_eq!(code, Some(0), "{what}: {text}");
        assert_eq!(
            repo.cargo_calls().len(),
            calls + 1,
            "{what}: it did not build again: {text}"
        );
        assert_eq!(repo.link("current"), Some(ids[target].clone()), "{what}");
        let kokewm = version(target).join("bin/kokewm");
        assert!(read(&kokewm).contains(&ids[target]), "{what}");
        let mode = fs::metadata(&kokewm).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755, "{what}");
    }
    let mut both = ids.to_vec();
    both.sort();
    assert_eq!(repo.versions(), both);
}

/// An install whose build waits for the build lock (an agent's build or test holds
/// `target/locks/build.lock`) says so before it waits, instead of standing silent, and
/// builds once the lock is free. It waits before it takes the prefix's lock, and so before
/// "building".
#[test]
fn an_install_says_when_it_waits_for_the_build_lock() {
    let repo = Repo::new("install_session_lock_wait");
    let lock = repo.root.join("target/locks/build.lock");
    fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let held = repo.artifacts.path("lock-held");
    let mut holder = fixture_command("flock", &[])
        .arg(&lock)
        .args(["bash", "-c"])
        .arg(format!(": >'{}'; sleep 2", held.display()))
        .spawn()
        .expect("flock");
    let started = Deadline::after(Duration::from_secs(10))
        .poll(Duration::from_millis(20), || held.exists().then_some(()));
    assert!(started.is_some(), "the holder takes the lock");

    let (code, text) = repo.install("install.txt", &[]);
    let _ = holder.wait();

    assert_eq!(code, Some(0), "{text}");
    let waiting = format!("waiting for {}", lock.display());
    let at = text
        .lines()
        .position(|l| l.contains(&waiting))
        .unwrap_or_else(|| panic!("{waiting}: {text}"));
    let building = text
        .lines()
        .position(|l| l.starts_with("building "))
        .unwrap();
    assert!(at < building, "{text}");
    assert_eq!(repo.cargo_calls().len(), 1);
}

/// An install that takes the build lock and one whose caller holds it (`--no-lock`), into
/// the same prefix, both end: the first takes the build lock before the prefix's, so it
/// never holds the prefix while it waits for the lock the second's caller holds and the
/// second waits for the prefix.
#[test]
fn an_install_and_one_whose_caller_holds_the_build_lock_both_end() {
    let repo = Repo::new("install_session_lock_order");
    let first = repo.head();
    let first_id = repo.build_id();
    repo.commit("# the second\n");
    let second_id = repo.build_id();
    let lock = repo.root.join("target/locks/build.lock");
    fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let (held, go) = (
        repo.artifacts.path("lock-held"),
        repo.artifacts.path("lock-go"),
    );
    let mut caller = Spawned::new(
        holding_the_lock(
            &lock,
            &held,
            &go,
            &repo.installer(&[], &repo.prefix, &["--no-lock"]),
        )
        .stdout(fs::File::create(repo.artifacts.path("caller.txt")).unwrap())
        .stderr(fs::File::create(repo.artifacts.path("caller-errors.txt")).unwrap()),
    );
    let holds = Deadline::after(Duration::from_secs(10))
        .poll(Duration::from_millis(20), || held.exists().then_some(()));
    assert!(holds.is_some(), "the caller takes the build lock");
    let out = repo.artifacts.path("install.txt");
    let mut install = Spawned::new(
        repo.installer(&[], &repo.prefix, &["--commit", &first])
            .stdout(fs::File::create(&out).unwrap())
            .stderr(fs::File::create(repo.artifacts.path("install-errors.txt")).unwrap()),
    );
    let waiting = format!("waiting for {}", lock.display());
    let waits = Deadline::after(Duration::from_secs(20)).poll(Duration::from_millis(20), || {
        fs::read_to_string(&out)
            .is_ok_and(|text| text.contains(&waiting))
            .then_some(())
    });
    assert!(
        waits.is_some(),
        "the install waits for the build lock: {}",
        read(&out)
    );
    fs::write(&go, "").unwrap();

    let deadline = Deadline::after(Duration::from_secs(60));
    let ended = deadline.poll(Duration::from_millis(50), || {
        Some((install.ended()?, caller.ended()?))
    });
    let (install_status, caller_status) = ended.unwrap_or_else(|| {
        panic!(
            "the installs did not both end within {:?} (each waits for a lock the other \
             holds): {}",
            deadline.timeout(),
            read(&out)
        )
    });
    assert!(caller_status.success(), "{caller_status:?}");
    assert!(
        install_status.success(),
        "{install_status:?}: {}",
        read(&out)
    );
    assert_eq!(repo.link("current"), Some(first_id));
    assert_eq!(repo.link("previous"), Some(second_id));
}

/// An install from a linked worktree of the repository waits for the main checkout's build
/// lock, the one the agents' builds take, not for one of its own worktree's.
#[test]
fn an_install_from_a_linked_worktree_waits_for_the_main_checkouts_build_lock() {
    let repo = Repo::new("install_session_worktree_lock");
    let worktree = repo.artifacts.path("linked");
    repo.git(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        worktree.to_str().unwrap(),
    ]);
    let lock = repo.root.join("target/locks/build.lock");
    fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let (held, go) = (
        repo.artifacts.path("lock-held"),
        repo.artifacts.path("lock-go"),
    );
    let _holder = Spawned::new(&mut holding_the_lock(
        &lock,
        &held,
        &go,
        &fixture_command("true", &[]),
    ));
    let holds = Deadline::after(Duration::from_secs(10))
        .poll(Duration::from_millis(20), || held.exists().then_some(()));
    assert!(holds.is_some(), "the holder takes the build lock");
    let out = repo.artifacts.path("install.txt");
    let mut install = Spawned::new(
        repo.installer_in(&worktree, &[], &repo.prefix, &[])
            .stdout(fs::File::create(&out).unwrap())
            .stderr(fs::File::create(repo.artifacts.path("install-errors.txt")).unwrap()),
    );

    let waiting = format!("waiting for {}", lock.display());
    let waits = Deadline::after(Duration::from_secs(20)).poll(Duration::from_millis(20), || {
        let ended = install.ended().is_some();
        let text = fs::read_to_string(&out).unwrap_or_default();
        (ended || text.contains(&waiting)).then_some(text)
    });
    let text = waits.expect("the install neither waits nor ends");
    assert!(text.contains(&waiting), "{waiting}: {text}");
    fs::write(&go, "").unwrap();
    let status = Deadline::after(Duration::from_secs(60))
        .poll(Duration::from_millis(50), || install.ended())
        .expect("the install ends once the lock is free");
    assert!(status.success(), "{status:?}: {}", read(&out));
}

/// J-12032: an install of a version that was complete when it first looked (so it took no
/// build lock) but is gone once it holds the prefix (another install removed it meanwhile)
/// lets the prefix go, takes the build lock, saying that it waits for it, and only then the
/// prefix again: it neither builds without the build lock nor holds the prefix while it
/// waits for it.
#[test]
fn an_install_whose_version_went_while_it_waited_takes_the_build_lock_again_first() {
    let repo = Repo::new("install_session_lock_retake");
    let id = repo.build_id();
    assert_eq!(repo.install("install.txt", &[]).0, Some(0));
    let calls = repo.cargo_calls().len();
    let build_lock = repo.root.join("target/locks/build.lock");
    fs::create_dir_all(build_lock.parent().unwrap()).unwrap();
    let prefix_lock = repo.prefix.join(".install.lock");
    let deadline = Deadline::after(Duration::from_secs(60));
    // A holder of `lock` the test lets go by making its `go` file.
    let hold = |lock: &Path, name: &str| {
        let held = repo.artifacts.path(&format!("{name}-held"));
        let go = repo.artifacts.path(&format!("{name}-go"));
        let holder = Spawned::new(&mut holding_the_lock(
            lock,
            &held,
            &go,
            &fixture_command("true", &[]),
        ));
        let holds = deadline.poll(Duration::from_millis(20), || held.exists().then_some(()));
        assert!(holds.is_some(), "the test holds {}", lock.display());
        (holder, go)
    };
    let (_prefix_holder, prefix_go) = hold(&prefix_lock, "prefix");
    let (_build_holder, build_go) = hold(&build_lock, "build");
    let out = repo.artifacts.path("again.txt");
    let mut install = Spawned::new(
        repo.installer(&[], &repo.prefix, &[])
            .stdout(fs::File::create(&out).unwrap())
            .stderr(fs::File::create(repo.artifacts.path("again-errors.txt")).unwrap()),
    );
    let waits = deadline.poll(Duration::from_millis(20), || {
        waits_in_flock(install.id()).then_some(())
    });
    assert!(
        waits.is_some(),
        "the install waits for the prefix: {}",
        read(&out)
    );
    let version = repo.prefix.join("versions").join(&id);
    fs::rename(
        &version,
        repo.prefix.join(format!("versions/.{id}.removing")),
    )
    .unwrap();
    fs::write(&prefix_go, "").unwrap();

    let waiting = format!("waiting for {}", build_lock.display());
    let text = deadline
        .poll(Duration::from_millis(20), || {
            let ended = install.ended().is_some();
            let text = fs::read_to_string(&out).unwrap_or_default();
            (ended || text.contains(&waiting)).then_some(text)
        })
        .unwrap_or_else(|| panic!("the install neither waits nor ends: {}", read(&out)));
    assert!(
        text.contains(&waiting),
        "the install built while the test held the build lock: {text}"
    );
    let prefix_free = output(
        fixture_command("flock", &[])
            .arg("-n")
            .arg(&prefix_lock)
            .arg("true"),
    );
    assert!(
        prefix_free.status.success(),
        "the install holds the prefix while it waits for the build lock: {text}"
    );
    fs::write(&build_go, "").unwrap();

    let status = deadline
        .poll(Duration::from_millis(50), || install.ended())
        .unwrap_or_else(|| panic!("the install did not end: {}", read(&out)));
    assert!(status.success(), "{status:?}: {}", read(&out));
    assert_eq!(repo.cargo_calls().len(), calls + 1, "{}", read(&out));
    assert_eq!(read(&version.join("BUILD")).trim(), id);
    for bin in ["kokewm", "kokectl", "kokewm-session"] {
        assert!(version.join("bin").join(bin).is_file(), "{bin}");
    }
    assert_eq!(repo.link("current"), Some(id));
}

/// An incomplete `current` (its `bin/kokectl` lost) is built again before it is replaced:
/// a build that fails leaves it where `current` points, so that GDM still finds the
/// launcher; the running session that version started keeps its files until the new build
/// takes their place.
#[test]
fn a_failed_rebuild_of_an_incomplete_current_keeps_it() {
    let repo = Repo::new("install_session_rebuild_fails");
    let id = repo.build_id();
    assert_eq!(repo.install("install.txt", &[]).0, Some(0));
    let version = repo.prefix.join("versions").join(&id);
    fs::remove_file(version.join("bin/kokectl")).unwrap();
    fs::write(repo.artifacts.path("cargo-fails"), "").unwrap();

    let (code, text) = repo.install("again.txt", &[]);

    assert_eq!(code, Some(1), "{text}");
    assert_eq!(repo.link("current"), Some(id.clone()));
    assert!(
        repo.prefix.join("current/bin/kokewm-session").is_file(),
        "current points at nothing: {:?} {text}",
        repo.versions()
    );
    assert_eq!(repo.versions(), [id]);
}

/// W8-R4#2 (J-12032's fds): what git runs for an install that holds its locks (the build
/// lock, the prefix's and the build directory's) holds none of them, so that nothing it
/// leaves behind (a hook's background job) keeps a lock after the install. Two children
/// note every file they hold open: a post-checkout hook of the repository, which the build's
/// worktree runs at `git worktree add` (the first install) and at `git checkout` (the next),
/// and a stand-in `git` first in `PATH` for `tty-run.sh --build-id`'s calls (the ones with
/// `--no-optional-locks`), which then runs git.
#[test]
fn git_children_inherit_no_lock_fds() {
    let repo = Repo::new("install_session_git_fds");
    let hook_notes = repo.artifacts.path("hook-fds");
    let build_id_notes = repo.artifacts.path("build-id-fds");
    // `|| :`: the fd the glob read the directory through is closed by then, and a hook that
    // fails fails the checkout.
    let notes = |into: &Path| {
        format!(
            "{{ echo \"== $0 $*\"; for fd in /proc/$$/fd/*; do readlink \"$fd\" || :; done; }} >>'{}'\n",
            into.display()
        )
    };
    write(
        &repo.root.join(".git/hooks/post-checkout"),
        &format!("#!/bin/bash\n{}", notes(&hook_notes)),
        0o755,
    );
    write(
        &repo.bin.join("git"),
        &format!(
            "#!/bin/bash\nif [[ $1 == --no-optional-locks ]]; then\n{}fi\nexec '{}' \"$@\"\n",
            notes(&build_id_notes),
            on_path("git").display()
        ),
        0o755,
    );

    for (name, change) in [
        ("install-1.txt", None),
        ("install-2.txt", Some("# another\n")),
    ] {
        if let Some(change) = change {
            repo.commit(change);
        }
        let (code, text, errors) = repo.install_with(name, &[], &[]);
        assert_eq!(code, Some(0), "{name}: {text}{errors}");
    }

    let hook = fs::read_to_string(&hook_notes).unwrap_or_default();
    let build_id = fs::read_to_string(&build_id_notes).unwrap_or_default();
    assert_eq!(
        hook.lines().filter(|l| l.starts_with("== ")).count(),
        2,
        "the hook did not run at both installs: {hook}"
    );
    assert!(
        build_id.lines().any(|l| l.starts_with("== ")),
        "--build-id's git did not run: {build_id}"
    );
    // The install's own locks, all in the test's artifacts (a lock its caller holds, such as
    // a gate's, is the caller's to hold).
    let own = repo.artifacts.dir().display().to_string();
    let held: Vec<&str> = hook
        .lines()
        .chain(build_id.lines())
        .filter(|l| l.starts_with(&own))
        .filter(|l| l.ends_with("build.lock") || l.ends_with(".install.lock"))
        .collect();
    assert!(
        held.is_empty(),
        "a git child holds the install's locks: {held:?}\nhook:\n{hook}\nbuild id:\n{build_id}"
    );
}

/// On a fresh home with no `kokewm-portals.conf`, the installer installs `data/kokewm-portals.conf`
/// into `$XDG_CONFIG_HOME/xdg-desktop-portal/kokewm-portals.conf`; an existing user file is kept
/// as is. `--offline` passes `--offline` to cargo and skips online NuGet restore, while the
/// default falls back to an online locked `dotnet restore` when the offline restore says a
/// package is missing from the local cache (NU1101).
#[test]
fn the_installer_installs_portals_conf_and_restores_missing_dotnet_packages() {
    let repo = Repo::new("install_session_portals_and_dotnet");
    let portals = repo
        .home
        .join(".config/xdg-desktop-portal/kokewm-portals.conf");
    repo.restoring_dotnet(
        "error NU1101: Unable to find package Microsoft.Extensions.Hosting. No packages exist \
         with this id in source(s): empty-feed",
    );
    let restored = repo.artifacts.path("dotnet-restored");

    // --offline skips online restore, passes --offline to cargo, and fails when cache is cold.
    let (code, text) = repo.install("offline-cold.txt", &["--offline"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(
        repo.cargo_calls()
            .last()
            .is_some_and(|c| c.contains("build --offline --locked")),
        "{:?}",
        repo.cargo_calls()
    );
    assert!(!restored.exists(), "offline install restored online");

    // Default install falls back to online locked restore and installs portals conf if absent.
    let (code, text) = repo.install("online.txt", &[]);
    assert_eq!(code, Some(0), "{text}");
    assert!(restored.exists(), "online fallback did not run: {text}");
    let calls = repo.dotnet_calls();
    assert!(
        calls
            .iter()
            .any(|l| l.starts_with(&format!("restore {DOTNET_PROJECT} "))
                && l.contains("--configfile policy/nuget.config")
                && l.contains("--locked-mode")
                && !l.contains("--source")),
        "{calls:?}"
    );
    assert_eq!(read(&portals), read(&workspace().join(PORTALS)));

    // An existing user portals conf is never overwritten.
    write(&portals, "[preferred]\ndefault=gtk\n", 0o644);
    repo.commit("# another\n");
    let (code, text) = repo.install("keep-portals.txt", &[]);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(read(&portals), "[preferred]\ndefault=gtk\n");
}

/// ADR-037: xdg-desktop-portal hears of kokeWM's own backend by a link in the user's data
/// directory that follows the current version, for the session's data directories do not hold
/// the prefix. What is there already stays.
#[test]
fn the_installer_links_kokewms_portal_backend_and_keeps_anothers() {
    let repo = Repo::new("install_session_backend");
    let link = repo.home.join(BACKEND_LINK);
    let would = format!("would link: {}", link.display());

    let (code, text) = repo.install("dry-run.txt", &["--dry-run"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains(&would), "{text}");
    assert!(fs::symlink_metadata(&link).is_err(), "{text}");

    let (code, text) = repo.install("install.txt", &[]);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains(&format!("linked: {}", link.display())),
        "{text}"
    );
    let target = fs::read_link(&link).expect("a link");
    assert!(
        target.ends_with("current/share/xdg-desktop-portal/portals/kokewm.portal"),
        "{}",
        target.display()
    );
    assert_eq!(read(&link), read(&workspace().join(BACKEND)));

    let (code, text) = repo.install("again.txt", &[]);
    assert_eq!(code, Some(0), "{text}");
    assert!(!text.contains("kokewm.portal"), "{text}");
    assert_eq!(fs::read_link(&link).expect("a link"), target);

    fs::remove_file(&link).unwrap();
    write(&link, "[portal]\n", 0o644);
    let (code, text) = repo.install("kept.txt", &[]);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains(&format!("kept: {}", link.display())),
        "{text}"
    );
    assert_eq!(read(&link), "[portal]\n");

    fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink("/nonexistent/kokewm.portal", &link).unwrap();
    let (code, text) = repo.install("dangling.txt", &[]);
    assert_eq!(code, Some(0), "{text}");
    let kept = format!("kept: {} (a link that leads nowhere", link.display());
    assert!(text.contains(&kept), "{text}");
}

/// ADR-037 and ADR-042: a portals' configuration from before what kokeWM serves now stays as
/// it is, and the installer says each line it lacks, and no line it has.
#[test]
fn a_portals_conf_of_before_is_told_of_the_lines_it_lacks() {
    let repo = Repo::new("install_session_portal_lines");
    let portals = repo
        .home
        .join(".config/xdg-desktop-portal/kokewm-portals.conf");
    let shortcuts = "org.freedesktop.impl.portal.GlobalShortcuts=kokewm";
    let remote = "org.freedesktop.impl.portal.RemoteDesktop=gnome \
                  org.freedesktop.impl.portal.InputCapture=gnome \
                  org.freedesktop.impl.portal.Clipboard=gnome";
    let old = "[preferred]\ndefault=kde\n";
    let named = format!("{old}{shortcuts}\n");
    for (output, args, has, lacks) in [
        (
            "dry-run.txt",
            &["--dry-run"][..],
            old,
            format!("{shortcuts} {remote}"),
        ),
        ("install.txt", &[], old, format!("{shortcuts} {remote}")),
        ("some.txt", &[], named.as_str(), remote.to_owned()),
    ] {
        write(&portals, has, 0o644);
        let (code, text) = repo.install(output, args);
        assert_eq!(code, Some(0), "{text}");
        let told = text.lines().any(|l| {
            l.starts_with(&format!("note: {} ", portals.display()))
                && l.ends_with(&format!(": {lacks}"))
        });
        assert!(told, "{text}");
        assert_eq!(read(&portals), has);
    }

    let lines = remote.replace(' ', "\n");
    write(&portals, &format!("{named}{lines}\n"), 0o644);
    let (code, text) = repo.install("named.txt", &[]);
    assert_eq!(code, Some(0), "{text}");
    assert!(!text.contains("note: "), "{text}");
}

/// The installer's offline restore (its look for the policy host's packages in the local
/// NuGet cache) runs capped, under the build lock, with its output kept in
/// `BUILD-DIR/restore-offline.log`, and only packages missing from the cache (NU1101,
/// NU1102) send the install online: any other failure, here the lock file not matching
/// the project (NU1004), ends the install (exit 1, naming the log) with nothing restored
/// online and nothing installed.
#[test]
fn only_packages_missing_from_the_cache_send_the_restore_online() {
    let repo = Repo::new("install_session_restore_error");
    let error = "error NU1004: The packages lock file is inconsistent with the project \
                 dependencies so restore cannot be run in locked mode.";
    repo.restoring_dotnet(error);

    let (code, text, errors) = repo.install_with("install.txt", &[], &[]);

    let calls = repo.dotnet_calls();
    assert!(
        !calls
            .iter()
            .any(|l| l.starts_with("restore ") && !l.contains("--source")),
        "it restored online: {calls:?}"
    );
    assert_eq!(code, Some(1), "{text}{errors}");
    let log = repo.root.join("target/install-session/restore-offline.log");
    assert!(
        errors.contains(&log.display().to_string()),
        "{} is not named: {errors}",
        log.display()
    );
    assert!(read(&log).contains(error), "{}", read(&log));
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(
        calls[0].starts_with(&format!("restore {DOTNET_PROJECT} --source "))
            && calls[0].contains("|parent=timeout|lock=held|"),
        "the offline restore did not run capped under the build lock: {calls:?}"
    );
    assert_eq!(repo.link("current"), None);
    assert!(repo.versions().is_empty(), "{:?}", repo.versions());
}

/// W8-R4#1: the offline restore goes online only when dotnet itself failed (exit 1) and every
/// error it printed says a package is missing. One that ended otherwise (here exit 124, as
/// `timeout` ends it, after an NU1101), or that printed an error without a code beside an
/// NU1101, ends the install (exit 1, naming its log) with nothing restored online and
/// nothing installed. An NU1101 alone in another language (shaped like the Japanese of the
/// user's machine; MSBuild does not translate its `error` keyword) still goes online.
#[test]
fn a_timed_out_offline_restore_does_not_go_online() {
    let nu1101 = "error NU1101: Unable to find package Microsoft.Extensions.Hosting. No \
                  packages exist with this id in source(s): empty-feed";
    let mut installs = Vec::new();
    for (name, cache_error, status) in [
        ("install_session_restore_timed_out", nu1101.to_owned(), 124),
        (
            "install_session_restore_uncoded_error",
            format!("{nu1101}\nKoke.Policy.Launcher.csproj : error : x"),
            1,
        ),
    ] {
        let repo = Repo::new(name);
        repo.restoring_dotnet_with(&cache_error, status);
        let (code, text, errors) = repo.install_with("install.txt", &[], &[]);
        installs.push((name, repo, code, format!("{text}{errors}"), errors));
    }

    let online: Vec<(&str, Vec<String>)> = installs
        .iter()
        .map(|(name, repo, ..)| (*name, repo.dotnet_calls()))
        .filter(|(_, calls)| {
            calls
                .iter()
                .any(|l| l.starts_with("restore ") && !l.contains("--source"))
        })
        .collect();
    assert!(online.is_empty(), "it restored online: {online:#?}");
    for (name, repo, code, said, errors) in &installs {
        assert_eq!(*code, Some(1), "{name}: {said}");
        let log = repo.root.join("target/install-session/restore-offline.log");
        assert!(
            errors.contains(&log.display().to_string()),
            "{name}: {} is not named: {errors}",
            log.display()
        );
        assert_eq!(repo.link("current"), None, "{name}");
        assert!(repo.versions().is_empty(), "{name}: {:?}", repo.versions());
    }

    let repo = Repo::new("install_session_restore_localized");
    repo.restoring_dotnet(
        "error NU1101: パッケージ Microsoft.Extensions.Hosting が見つかりません。ソース empty-feed \
         には、この ID のパッケージがありません。\n  Koke.Policy.Launcher.csproj を復元できませんでした \
         (85 ミリ秒)。",
    );
    let (code, text, errors) = repo.install_with("install.txt", &[], &[]);
    assert_eq!(code, Some(0), "the localized NU1101: {text}{errors}");
    assert!(
        repo.artifacts.path("dotnet-restored").exists(),
        "the localized NU1101 did not go online: {text}{errors}"
    );
}

/// The restores take their feeds from `policy/nuget.config` and their command lines alone:
/// none of them (the installer's offline one and its online one, `stage.sh`'s through
/// `policy-host.sh`) sees a variable through which MSBuild or NuGet would take a feed or a
/// fallback folder of the caller's ([`FEED_VARS`]). The caller's `NUGET_PACKAGES` (where
/// the local cache is) stays.
#[test]
fn the_restores_see_no_feeds_of_the_callers() {
    let repo = Repo::new("install_session_restore_feeds");
    repo.restoring_dotnet("error NU1101: Unable to find package Microsoft.Extensions.Hosting.");
    let feed = repo.artifacts.path("feed");
    let packages = repo.artifacts.path("packages");
    let mut vars: Vec<(&str, &OsStr)> = FEED_VARS
        .iter()
        .map(|name| (*name, feed.as_os_str()))
        .collect();
    vars.push(("NUGET_PACKAGES", packages.as_os_str()));

    let (code, text, errors) = repo.install_with("install.txt", &[], &vars);

    assert_eq!(code, Some(0), "{text}{errors}");
    let restores: Vec<String> = repo
        .dotnet_calls()
        .into_iter()
        .filter(|l| l.starts_with("restore "))
        .collect();
    // The launcher's from the empty feed and then the network's, the SDK's, and the publish's.
    assert_eq!(restores.len(), 4, "{restores:?}");
    for call in &restores {
        assert!(
            call.ends_with("|feeds="),
            "a restore sees feeds of the caller's: {call}"
        );
        assert!(
            call.contains(&format!("|packages={}|", packages.display())),
            "the caller's NUGET_PACKAGES did not reach the restore: {call}"
        );
    }
}

/// The installer keeps to the test's own XDG directories whatever the caller's environment
/// says (check.sh runs these tests in the environment it was started in): an
/// `XDG_CONFIG_HOME` or `XDG_DATA_HOME` of the caller's receives nothing, and a
/// `kokewm-portals.conf` in the caller's `XDG_CONFIG_DIRS` or `XDG_DATA_DIRS` hides nothing
/// from the install.
#[test]
fn an_install_keeps_to_the_tests_own_xdg_directories() {
    let repo = Repo::new("install_session_caller_xdg");
    let caller = repo.artifacts.path("caller");
    let config_home = caller.join("config");
    let data_home = caller.join("data");
    let config_dirs = caller.join("etc/xdg");
    let data_dirs = caller.join("share");
    for dir in [&config_home, &data_home] {
        fs::create_dir_all(dir).unwrap();
    }
    for dir in [&config_dirs, &data_dirs] {
        write(
            &dir.join("xdg-desktop-portal/kokewm-portals.conf"),
            "[preferred]\ndefault=gtk\n",
            0o644,
        );
    }
    let parent = [
        ("XDG_CONFIG_HOME", config_home.as_os_str()),
        ("XDG_DATA_HOME", data_home.as_os_str()),
        ("XDG_CONFIG_DIRS", config_dirs.as_os_str()),
        ("XDG_DATA_DIRS", data_dirs.as_os_str()),
    ];

    let out = output(&mut repo.installer(&parent, &repo.prefix, &[]));

    let text = String::from_utf8_lossy(&out.stdout);
    repo.artifacts.write(
        "install.txt",
        format!("{text}\n{}", String::from_utf8_lossy(&out.stderr)),
    );
    assert_eq!(out.status.code(), Some(0), "{text}");
    for dir in [&config_home, &data_home] {
        assert_eq!(
            fs::read_dir(dir).unwrap().count(),
            0,
            "{} was written: {text}",
            dir.display()
        );
    }
    assert_eq!(
        read(
            &repo
                .home
                .join(".config/xdg-desktop-portal/kokewm-portals.conf")
        ),
        read(&workspace().join(PORTALS))
    );
}

/// A `kokewm-portals.conf` in one of xdg-desktop-portal's configuration directories (here a
/// system configuration directory, the second system data directory and the user's data
/// directory by the XDG variables, and its own two) is found: the installer installs none in
/// the user's configuration directory, nor says it would.
#[test]
fn a_portals_conf_in_one_of_the_portals_directories_is_not_installed_again() {
    let repo = Repo::new("install_session_portals_found");
    let portals = repo
        .home
        .join(".config/xdg-desktop-portal/kokewm-portals.conf");
    let would = format!("would install: {}", portals.display());
    for (n, dir) in [
        repo.config_dirs.join("xdg-desktop-portal"),
        repo.data_dirs[1].join("xdg-desktop-portal"),
        repo.home.join(".local/share/xdg-desktop-portal"),
        repo.portal_own_dirs[0].clone(),
        repo.portal_own_dirs[1].clone(),
    ]
    .iter()
    .enumerate()
    {
        let found = dir.join("kokewm-portals.conf");
        write(&found, "[preferred]\ndefault=gtk\n", 0o644);

        let (code, text) = repo.install(&format!("dry-run-{n}.txt"), &["--dry-run"]);
        assert_eq!(code, Some(0), "{text}");
        assert!(!text.contains(&would), "{}: {text}", found.display());
        let (code, text) = repo.install(&format!("install-{n}.txt"), &[]);
        assert_eq!(code, Some(0), "{text}");
        assert!(!portals.exists(), "{}: {text}", found.display());

        fs::remove_file(&found).unwrap();
    }
}

/// The three scripts (the installer, the launcher and U4's) list xdg-desktop-portal (1.22)'s
/// configuration directories by the XDG variables, in its order: the user's configuration
/// directory, each of `XDG_CONFIG_DIRS`, its own `/etc/xdg-desktop-portal`, the user's data
/// directory, each of `XDG_DATA_DIRS` and its own `/usr/share/xdg-desktop-portal`. A relative
/// directory counts for nothing (as for kokewm's own directories), and an unset or empty list
/// is the XDG default. The tests' seam [`PORTAL_OWN_DIRS_VAR`] gives its own two in their
/// places, the first the `/etc` one's and the second the `/usr/share` one's: a missing, empty
/// or relative one gives nothing in its place, one after the second counts for nothing, and
/// an empty value is the two of xdg-desktop-portal.
#[test]
fn the_scripts_list_the_portals_xdg_directories_in_its_order() {
    let defaults: (&[(&str, &str)], &[&str]) = (
        &[],
        &[
            "/home/u/.config/xdg-desktop-portal",
            "/etc/xdg/xdg-desktop-portal",
            "/etc/xdg-desktop-portal",
            "/home/u/.local/share/xdg-desktop-portal",
            "/usr/local/share/xdg-desktop-portal",
            "/usr/share/xdg-desktop-portal",
            "/usr/share/xdg-desktop-portal",
        ],
    );
    let given: (&[(&str, &str)], &[&str]) = (
        &[
            ("XDG_CONFIG_HOME", "/c"),
            ("XDG_CONFIG_DIRS", "/a:relative:/b/"),
            ("XDG_DATA_HOME", "relative"),
            ("XDG_DATA_DIRS", ""),
        ],
        &[
            "/c/xdg-desktop-portal",
            "/a/xdg-desktop-portal",
            "/b/xdg-desktop-portal",
            "/etc/xdg-desktop-portal",
            "/home/u/.local/share/xdg-desktop-portal",
            "/usr/local/share/xdg-desktop-portal",
            "/usr/share/xdg-desktop-portal",
            "/usr/share/xdg-desktop-portal",
        ],
    );
    let own: (&[(&str, &str)], &[&str]) = (
        &[(PORTAL_OWN_DIRS_VAR, "/o/etc:/o/share")],
        &[
            "/home/u/.config/xdg-desktop-portal",
            "/etc/xdg/xdg-desktop-portal",
            "/o/etc",
            "/home/u/.local/share/xdg-desktop-portal",
            "/usr/local/share/xdg-desktop-portal",
            "/usr/share/xdg-desktop-portal",
            "/o/share",
        ],
    );
    let own_empty: (&[(&str, &str)], &[&str]) = (&[(PORTAL_OWN_DIRS_VAR, "")], defaults.1);
    let own_odd: (&[(&str, &str)], &[&str]) = (
        &[(PORTAL_OWN_DIRS_VAR, "relative:/o/share:/o/third")],
        &[
            "/home/u/.config/xdg-desktop-portal",
            "/etc/xdg/xdg-desktop-portal",
            "/home/u/.local/share/xdg-desktop-portal",
            "/usr/local/share/xdg-desktop-portal",
            "/usr/share/xdg-desktop-portal",
            "/o/share",
        ],
    );
    let own_one: (&[(&str, &str)], &[&str]) = (
        &[(PORTAL_OWN_DIRS_VAR, "/o/etc")],
        &[
            "/home/u/.config/xdg-desktop-portal",
            "/etc/xdg/xdg-desktop-portal",
            "/o/etc",
            "/home/u/.local/share/xdg-desktop-portal",
            "/usr/local/share/xdg-desktop-portal",
            "/usr/share/xdg-desktop-portal",
        ],
    );
    for script in [INSTALLER, LAUNCHER, U4] {
        for (vars, dirs) in [defaults, given, own, own_empty, own_odd, own_one] {
            let out = output(
                fixture_command("bash", &[])
                    .arg("-c")
                    .arg("source \"$1\" && portal_config_dirs")
                    .arg("bash")
                    .arg(workspace().join(script))
                    .env("HOME", "/home/u")
                    .envs(vars.iter().copied())
                    .stdin(Stdio::null()),
            );
            assert!(out.status.success(), "{script}: {out:?}");
            let said = String::from_utf8_lossy(&out.stdout);
            assert_eq!(said.lines().collect::<Vec<_>>(), dirs, "{script}: {vars:?}");
        }
    }
}

/// The user's own path of `kokewm-portals.conf` is checked whole: a file there is kept, also
/// when `XDG_CONFIG_HOME` holds a newline, which splits the list of the portal's directories
/// (a line each) and hides the file from it.
#[test]
fn a_portals_conf_at_a_config_home_with_a_newline_is_kept() {
    let repo = Repo::new("install_session_portals_newline");
    let config_home = repo.artifacts.path("a\nb");
    let portals = config_home.join("xdg-desktop-portal/kokewm-portals.conf");
    write(&portals, "[preferred]\ndefault=gtk\n", 0o644);
    let vars = [("XDG_CONFIG_HOME", config_home.as_os_str())];

    let (code, text, errors) = repo.install_with("install.txt", &[], &vars);

    assert_eq!(
        read(&portals),
        "[preferred]\ndefault=gtk\n",
        "{text}{errors}"
    );
    assert_eq!(code, Some(0), "{text}{errors}");
    let (code, text, _) = repo.install_with("dry-run.txt", &["--dry-run"], &vars);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        !text.contains(&format!("would install: {}", portals.display())),
        "{text}"
    );
}

/// Nothing at the user's path of `kokewm-portals.conf` is written over: a link there, also
/// one to nothing (which xdg-desktop-portal does not read), stays as it is.
#[test]
fn a_link_at_the_portals_path_is_kept() {
    let repo = Repo::new("install_session_portals_link");
    let portals = repo
        .home
        .join(".config/xdg-desktop-portal/kokewm-portals.conf");
    fs::create_dir_all(portals.parent().unwrap()).unwrap();
    symlink("nowhere", &portals).unwrap();

    let (code, text) = repo.install("install.txt", &[]);

    assert_eq!(
        fs::read_link(&portals).ok(),
        Some(PathBuf::from("nowhere")),
        "{text}"
    );
    assert_eq!(code, Some(0), "{text}");
    let (code, text) = repo.install("dry-run.txt", &["--dry-run"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        !text.contains(&format!("would install: {}", portals.display())),
        "{text}"
    );
}

/// The sample is written under a name of its own beside the user's path and published by a
/// link that never replaces a file: a `kokewm-portals.conf.new` there (here a link to a file
/// of the user's) is neither written through nor taken, also when the sample comes from the
/// commit (a version installed without its copy).
#[test]
fn the_portals_sample_is_not_written_through_a_link_beside_it() {
    let repo = Repo::new("install_session_portals_beside");
    assert_eq!(repo.install("install-1.txt", &[]).0, Some(0));
    let portals = repo
        .home
        .join(".config/xdg-desktop-portal/kokewm-portals.conf");
    let beside = portals.with_extension("conf.new");
    let mine = repo.home.join("mine.txt");
    let _ = fs::remove_file(&portals);
    fs::remove_file(
        repo.prefix
            .join("current/share/xdg-desktop-portal/kokewm-portals.conf"),
    )
    .unwrap();
    write(&mine, "mine\n", 0o644);
    fs::create_dir_all(portals.parent().unwrap()).unwrap();
    symlink(&mine, &beside).unwrap();

    let (code, text) = repo.install("install-2.txt", &[]);

    assert_eq!(read(&mine), "mine\n", "{text}");
    assert_eq!(fs::read_link(&beside).ok(), Some(mine), "{text}");
    assert_eq!(code, Some(0), "{text}");
    assert!(
        fs::symlink_metadata(&portals).is_ok_and(|m| m.file_type().is_file()),
        "{text}"
    );
    assert_eq!(read(&portals), read(&workspace().join(PORTALS)), "{text}");
}

/// A `kokewm-portals.conf` that appears at the user's path while the installer writes the
/// sample (here made by stand-ins of `install` and `chmod` just before they do their work on
/// a file in its directory) is kept, and the installer says so.
#[test]
fn a_portals_conf_made_while_the_sample_is_written_is_kept() {
    let repo = Repo::new("install_session_portals_race");
    let portals = repo
        .home
        .join(".config/xdg-desktop-portal/kokewm-portals.conf");
    let dir = portals.parent().unwrap();
    for program in ["install", "chmod"] {
        write(
            &repo.bin.join(program),
            &format!(
                "#!/bin/bash\n\
                 for a; do\n\
                   if [[ $a == '{dir}'/* && ! -e '{portals}' ]]; then echo mine >'{portals}'; fi\n\
                 done\n\
                 exec '{real}' \"$@\"\n",
                dir = dir.display(),
                portals = portals.display(),
                real = on_path(program).display(),
            ),
            0o755,
        );
    }
    fs::create_dir_all(dir).unwrap();

    let (code, text) = repo.install("install.txt", &[]);

    assert_eq!(read(&portals), "mine\n", "{text}");
    assert!(
        text.lines()
            .any(|l| l.starts_with(&format!("kept: {}", portals.display()))),
        "{text}"
    );
    assert_eq!(code, Some(0), "{text}");
}

/// A portals' configuration that cannot be written (here a file is where its directory would
/// be) fails nothing else: the version is installed and current, a warning says what to copy
/// by hand, and the sudo line still ends the output.
#[test]
fn a_portals_conf_that_cannot_be_written_fails_nothing_else() {
    let repo = Repo::new("install_session_portals_unwritable");
    let id = repo.build_id();
    let dir = repo.home.join(".config/xdg-desktop-portal");
    write(&dir, "not a directory\n", 0o644);

    let (code, text, errors) = repo.install_with("install.txt", &[], &[]);

    assert_eq!(code, Some(0), "{text}{errors}");
    assert_eq!(repo.link("current"), Some(id.clone()));
    assert_eq!(
        text.lines().last(),
        Some(repo.sudo_line().as_str()),
        "{text}"
    );
    let warning = format!(
        "install-session: could not write {}/kokewm-portals.conf; the version is installed: \
         copy {}/versions/{id}/share/xdg-desktop-portal/kokewm-portals.conf there by hand",
        dir.display(),
        repo.prefix.display()
    );
    assert!(
        errors.lines().any(|l| l.starts_with(&warning)),
        "{warning}: {errors}"
    );
}

/// The variable that tells [`an_install_leaves_the_callers_git_index_and_bash_env_alone`]
/// it runs as its own child, in the environment of a caller.
const CALLER_ENV_CHILD: &str = "KOKEWM_E2E_CALLER_ENV_CHILD";

/// An install reads and writes none of the caller's variables but [`KEPT`]: a `GIT_INDEX_FILE`
/// (a gate a git hook started has one) and a `BASH_ENV` of the caller's are left alone. They
/// are the caller's as a gate's would be, in the environment of the process that runs the
/// install (W8-R4#9: given only as `parent`, they never reached it, whatever
/// [`fixture_command`] cleared): the test runs itself again as a child with them, and that
/// child makes the repository and installs.
#[test]
fn an_install_leaves_the_callers_git_index_and_bash_env_alone() {
    if std::env::var_os(CALLER_ENV_CHILD).is_some() {
        let repo = Repo::new("install_session_caller_env");
        let out = output(&mut repo.installer(&[], &repo.prefix, &[]));
        let text = String::from_utf8_lossy(&out.stdout);
        repo.artifacts.write(
            "install.txt",
            format!("{text}\n{}", String::from_utf8_lossy(&out.stderr)),
        );
        assert_eq!(out.status.code(), Some(0), "{text}");
        return;
    }
    let caller = Artifacts::new("install_session_caller_env_outside");
    let index = caller.path("index");
    let bash_env = caller.path("bash-env");
    let read_marker = caller.path("bash-env-read");
    write(
        &bash_env,
        &format!(": >>'{}'\n", read_marker.display()),
        0o644,
    );
    let module = module_path!()
        .split_once("::")
        .map_or(module_path!(), |(_, module)| module);
    let name = format!("{module}::an_install_leaves_the_callers_git_index_and_bash_env_alone");

    let out = output(
        Command::new(std::env::current_exe().expect("the test binary"))
            .args([name.as_str(), "--exact", "--nocapture", "--test-threads=1"])
            .env(CALLER_ENV_CHILD, "1")
            .env("GIT_INDEX_FILE", &index)
            .env("BASH_ENV", &bash_env)
            .stdin(Stdio::null()),
    );

    let said = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    caller.write("child.txt", &said);
    assert_eq!(
        (index.exists(), read_marker.exists()),
        (false, false),
        "(the caller's index written, its BASH_ENV read): {said}"
    );
    assert!(out.status.success(), "{said}");
    assert!(said.contains("1 passed"), "the child ran no test: {said}");
}
