// SPDX-License-Identifier: GPL-3.0-or-later
//! What an e2e test leaves behind for inspection: `target/e2e-artifacts/<test>/` (logs,
//! stats, captures), emptied when the test starts and kept afterwards. A run that keeps its
//! own record (`scripts/effects-run.sh`) moves the tests' directories into it with
//! `KOKEWM_E2E_ARTIFACTS_ROOT`.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// The variable that names the root of the tests' own directories instead of
/// [`base_dir`].
const ROOT_VAR: &str = "KOKEWM_E2E_ARTIFACTS_ROOT";

/// The directory of every test's artifacts, `target/e2e-artifacts/`. The files directly in
/// it (`anomaly_log`) are kept across runs, also by a run that moves the tests' own
/// directories elsewhere.
pub(crate) fn base_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/e2e-artifacts")
}

/// The root of the tests' own directories given `KOKEWM_E2E_ARTIFACTS_ROOT`'s value: it,
/// when set and not empty, else [`base_dir`].
fn tests_root_in(root: Option<OsString>) -> PathBuf {
    root.filter(|root| !root.is_empty())
        .map_or_else(base_dir, PathBuf::from)
}

/// The artifact directory of one test.
#[derive(Debug)]
pub(crate) struct Artifacts {
    test: String,
    dir: PathBuf,
}

impl Artifacts {
    /// Creates an empty `target/e2e-artifacts/<test>/` (`<test>/` under
    /// `KOKEWM_E2E_ARTIFACTS_ROOT` when that is set).
    ///
    /// # Panics
    /// If the directory cannot be created.
    pub(crate) fn new(test: &str) -> Self {
        let dir = tests_root_in(std::env::var_os(ROOT_VAR)).join(test);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("cannot create {}: {e}", dir.display()));
        let dir = dir.canonicalize().expect("the artifact directory exists");
        Self {
            test: test.to_owned(),
            dir,
        }
    }

    /// The test's name, as given to [`Self::new`].
    pub(crate) fn test(&self) -> &str {
        &self.test
    }

    /// The path of the artifact `name`.
    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Writes the artifact `name`.
    ///
    /// # Panics
    /// If it cannot be written.
    pub(crate) fn write(&self, name: &str, contents: impl AsRef<[u8]>) {
        let path = self.path(name);
        fs::write(&path, contents)
            .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
    }

    /// The directory, for failure messages.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }
}

/// CP-M5a-1 C1-1: the tests' own directories go under the root a run gives in
/// `KOKEWM_E2E_ARTIFACTS_ROOT` (`scripts/effects-run.sh`: the run's record), else under
/// `target/e2e-artifacts/`; the shared files stay there.
#[test]
fn the_tests_directories_follow_the_root_a_run_gives() {
    assert_eq!(tests_root_in(None), base_dir());
    assert_eq!(tests_root_in(Some("".into())), base_dir());
    assert_eq!(
        tests_root_in(Some("/runs/load-1/e2e-artifacts".into())),
        Path::new("/runs/load-1/e2e-artifacts")
    );
}
