// SPDX-License-Identifier: GPL-3.0-or-later
//! A nested session whose policy is C# source a test puts in its configuration directory's
//! `policy/` (`[policy] source = "policy"`), which the launcher builds (m3-plan H5): an
//! installed kokeWM's session with its state, cache and data directories, kokewm logging the
//! decorations' debug lines ([`UI_DRIVE_LOG`]). It starts once the source runs on trial and
//! its decorations are declared.

use std::fs;
use std::path::{Path, PathBuf};

use crate::artifacts::Artifacts;
use crate::kokewm::Launch;
use crate::nested_policy::{
    CsPolicy, CsSetup, ON_TRIAL, UI_CHANGED, UI_DRIVE_LOG, launcher_dll, repository_data,
};

/// How a session of a policy's source is set up.
pub(crate) struct Source<'a> {
    /// The files of `policy/`: each one's name there and the file it copies.
    pub(crate) files: &'a [(&'a str, &'a Path)],
    /// The state directory, if not `<artifacts>/state` (a second session of the same one).
    pub(crate) state: Option<&'a Path>,
    /// The cache directory, if not `<artifacts>/cache` (a second session on the compiled
    /// sources of the first).
    pub(crate) cache: Option<&'a Path>,
    /// The `[animations]` table and what follows it.
    pub(crate) animations: &'a str,
    /// Added to kokewm's arguments.
    pub(crate) args: &'a [&'a str],
}

/// Which kokeWM a session of a policy's source runs: its kokewm, the launcher that builds the
/// source, and the data directory it was installed with.
pub(crate) struct Build {
    /// How kokewm is started (which build); the session sets the log filter.
    pub(crate) launch: Launch,
    /// The launcher's dll.
    pub(crate) launcher: PathBuf,
    /// The data directory (`--data-dir`).
    pub(crate) data: PathBuf,
}

impl Build {
    /// This tree's: the e2e's kokewm, the launcher scripts/check-cs.sh built and the
    /// repository's `data/`.
    pub(crate) fn this_tree() -> Self {
        Self {
            launch: Launch::default(),
            launcher: launcher_dll(),
            data: repository_data(),
        }
    }
}

/// A tier subject builds its archived commit with that commit's target framework.
pub(crate) fn archived_dll(cs: &Path, project: &str) -> PathBuf {
    let debug = cs.join("policy").join(project).join("bin/Debug");
    let dll = format!("{project}.dll");
    let mut builds = fs::read_dir(&debug)
        .unwrap_or_else(|e| panic!("{}: {e}", debug.display()))
        .map(|entry| entry.expect("a framework directory").path().join(&dll))
        .filter(|path| path.is_file());
    let path = builds
        .next()
        .unwrap_or_else(|| panic!("no {dll} under {}", debug.display()));
    assert!(
        builds.next().is_none(),
        "multiple builds of {dll} under {}",
        debug.display()
    );
    path
}

#[test]
fn an_archived_build_uses_its_own_framework_directory() {
    let build = Artifacts::new("an_archived_build_uses_its_own_framework_directory");
    let debug = build.path("policy/Koke.Policy.Launcher/bin/Debug");
    for framework in ["net9.0", "net11.0"] {
        let dll = debug.join(framework).join("Koke.Policy.Launcher.dll");
        fs::create_dir_all(debug.join(framework)).unwrap();
        fs::write(&dll, []).unwrap();
        assert_eq!(archived_dll(build.dir(), "Koke.Policy.Launcher"), dll);
        fs::remove_file(dll).unwrap();
    }
}

/// Starts the session of `source` in `artifacts`; also gives the state directory.
///
/// # Panics
/// If a file cannot be copied, the source does not run on trial, or declares no decoration.
pub(crate) fn start(artifacts: Artifacts, source: &Source<'_>) -> (CsPolicy, PathBuf) {
    start_logging(artifacts, source, UI_DRIVE_LOG)
}

/// As [`start`], kokewm logging `log` (which holds [`UI_DRIVE_LOG`]'s lines).
///
/// # Panics
/// As [`start`].
pub(crate) fn start_logging(
    artifacts: Artifacts,
    source: &Source<'_>,
    log: &'static str,
) -> (CsPolicy, PathBuf) {
    start_on(artifacts, source, log, &Build::this_tree(), |l| {
        l.contains(ON_TRIAL)
    })
}

/// As [`start_logging`], for a second session on the state directory of one in which the
/// source became the last good one: the host runs it at once, not on trial.
///
/// # Panics
/// As [`start`], the source running as the last good one in place of on trial.
pub(crate) fn start_last_good(
    artifacts: Artifacts,
    source: &Source<'_>,
    log: &'static str,
) -> (CsPolicy, PathBuf) {
    start_on(artifacts, source, log, &Build::this_tree(), |l| {
        l.contains("generation") && l.ends_with(" runs")
    })
}

/// Starts the session of `source` on `build`, kokewm logging `log`, once the host's line that
/// `runs` matches says the source runs and its decorations are declared; also gives the state
/// directory.
///
/// # Panics
/// As [`start`], the source running as `runs` says.
pub(crate) fn start_on(
    artifacts: Artifacts,
    source: &Source<'_>,
    log: &'static str,
    build: &Build,
    runs: impl Fn(&str) -> bool,
) -> (CsPolicy, PathBuf) {
    let policy = artifacts.path("config/policy");
    fs::create_dir_all(&policy).expect("the configuration's policy directory");
    for (name, from) in source.files {
        fs::copy(from, policy.join(name)).unwrap_or_else(|e| panic!("{}: {e}", from.display()));
    }
    let state = source
        .state
        .map_or_else(|| artifacts.path("state"), Path::to_owned);
    let cache = source
        .cache
        .map_or_else(|| artifacts.path("cache"), Path::to_owned);
    let [state_arg, cache] =
        [state.clone(), cache].map(|dir| dir.to_str().expect("a UTF-8 path").to_owned());
    let data = build.data.to_str().expect("a UTF-8 path");
    let mut args = vec![
        "--state-dir",
        &state_arg,
        "--cache-dir",
        &cache,
        "--data-dir",
        data,
    ];
    args.extend_from_slice(source.args);
    let setup = CsSetup {
        dll: build.launcher.clone(),
        policy: "source = \"policy\"\n",
        animations: source.animations,
        args: &args,
        launch: Launch {
            log: Some(log),
            ..build.launch
        },
        ..CsSetup::default_host()
    };
    let p = CsPolicy::start_set_up(artifacts, &setup, |_| {});
    p.wait_for_host_line("the source's run", 1, runs);
    p.wait_for("the source's decorations declared", 1, |l| {
        l.contains(UI_CHANGED)
    });
    (p, state)
}

/// A file of the repository, by its path from the root.
pub(crate) fn repository_file(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}
