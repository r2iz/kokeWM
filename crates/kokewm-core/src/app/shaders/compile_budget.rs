// SPDX-License-Identifier: GPL-3.0-or-later
//! The shaders whose pipelines ran out of the helper's budget (m7-plan 4.7, J-5507): kept
//! in the state directory by (the checked words' SHA-256, the driver's identity), so that a
//! later start refuses them as `COMPILE_BUDGET` without a helper. Another driver (a new
//! Mesa) tries again. One empty file per record: its name is the record.
//!
//! At most [`MAX_RECORDS`] are kept, the oldest out (CX16-7): a forgotten record costs one
//! helper run later. A record is made new (a link there is not followed, nothing truncated:
//! CX16-1) and not synced (a lost one costs one helper run too). `kokectl effects reset`
//! (no name) forgets them all, so that the next start tries again (AU-3).

use std::fs;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use koke_gpu::CacheIdentity;

/// Where the records are in the state directory.
pub(crate) const DIR: &str = "shaders/compile-budget";
/// The most records kept.
pub(crate) const MAX_RECORDS: usize = 4096;

/// The records of one state directory (none: none are kept across starts).
#[derive(Debug)]
pub(crate) struct CompileBudget {
    dir: Option<PathBuf>,
    cap: usize,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl CompileBudget {
    /// The records of the state directory `state`.
    pub(crate) fn new(state: Option<&Path>) -> Self {
        Self::with_cap(state, MAX_RECORDS)
    }

    /// [`CompileBudget::new`] keeping at most `cap` records.
    pub(crate) fn with_cap(state: Option<&Path>, cap: usize) -> Self {
        Self {
            dir: state.map(|s| s.join(DIR)),
            cap,
        }
    }

    fn path(&self, words: &[u8; 32], driver: &CacheIdentity) -> Option<PathBuf> {
        let name = format!("{}-{}", hex(words), hex(&driver.to_bytes()));
        Some(self.dir.as_ref()?.join(name))
    }

    /// Whether the pipelines of the words of SHA-256 `words` ran out of the budget on
    /// `driver`.
    pub(crate) fn is_over(&self, words: &[u8; 32], driver: &CacheIdentity) -> bool {
        self.path(words, driver)
            .and_then(|p| fs::symlink_metadata(p).ok())
            .is_some_and(|meta| meta.is_file())
    }

    /// Records that they did (the oldest records past the cap go).
    pub(crate) fn remember(&self, words: &[u8; 32], driver: &CacheIdentity) {
        let Some(path) = self.path(words, driver) else {
            return;
        };
        let created = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| {
                fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
                    .mode(0o600)
                    .open(&path)
                    .map(drop)
            });
        match created {
            Ok(()) => self.prune(),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => tracing::warn!("cannot record a shader past the pipeline budget: {e}"),
        }
    }

    /// Forgets every record.
    pub(crate) fn forget_all(&self) {
        let Some(entries) = self.dir.as_ref().and_then(|dir| fs::read_dir(dir).ok()) else {
            return;
        };
        for entry in entries.filter_map(Result::ok) {
            let _ = fs::remove_file(entry.path());
        }
    }

    /// Deletes the oldest records past the cap.
    fn prune(&self) {
        let Some(entries) = self.dir.as_ref().and_then(|dir| fs::read_dir(dir).ok()) else {
            return;
        };
        let mut records: Vec<(std::time::SystemTime, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        let past = records.len().saturating_sub(self.cap);
        if past == 0 {
            return;
        }
        records.sort();
        for (_, path) in records.into_iter().take(past) {
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use koke_gpu::CacheIdentity;

    use super::CompileBudget;

    fn driver(version: u32) -> CacheIdentity {
        CacheIdentity {
            vendor_id: 0x8086,
            device_id: 0x56a0,
            driver_version: version,
            uuid: [1; 16],
        }
    }

    #[test]
    fn a_record_holds_across_starts_for_its_driver_only() {
        let state = tempfile::tempdir().expect("a state directory");
        let budget = CompileBudget::new(Some(state.path()));
        assert!(!budget.is_over(&[7; 32], &driver(1)));
        budget.remember(&[7; 32], &driver(1));
        let next = CompileBudget::new(Some(state.path()));
        assert!(next.is_over(&[7; 32], &driver(1)));
        assert!(!next.is_over(&[8; 32], &driver(1)), "other words");
        assert!(
            !next.is_over(&[7; 32], &driver(2)),
            "another driver tries again"
        );
    }

    /// CX16-1: a link planted at a record's path is not followed (its target is not
    /// truncated), and the record holds all the same.
    #[test]
    fn a_link_at_a_records_path_leaves_its_target_alone() {
        let state = tempfile::tempdir().expect("a state directory");
        let outside = tempfile::tempdir().expect("a directory outside");
        let sentinel = outside.path().join("sentinel");
        std::fs::write(&sentinel, b"keep me").unwrap();
        let budget = CompileBudget::new(Some(state.path()));
        let path = budget.path(&[7; 32], &driver(1)).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&sentinel, &path).unwrap();
        budget.remember(&[7; 32], &driver(1));
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"keep me");
    }

    /// CX16-7: the records are capped by count, the oldest out, across starts.
    #[test]
    fn the_records_keep_the_newest_up_to_their_cap() {
        let state = tempfile::tempdir().expect("a state directory");
        let budget = CompileBudget::with_cap(Some(state.path()), 3);
        for n in 1..=5 {
            budget.remember(&[n; 32], &driver(1));
            // Distinct modification times, whatever the file system's clock grain.
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let next = CompileBudget::with_cap(Some(state.path()), 3);
        let over: Vec<u8> = (1..=5)
            .filter(|&n| next.is_over(&[n; 32], &driver(1)))
            .collect();
        assert_eq!(over, vec![3, 4, 5]);
    }

    /// AU-3: `kokectl effects reset` forgets the records: the next start tries again.
    #[test]
    fn forgetting_the_records_lets_the_next_start_try_again() {
        let state = tempfile::tempdir().expect("a state directory");
        let budget = CompileBudget::new(Some(state.path()));
        budget.remember(&[7; 32], &driver(1));
        budget.forget_all();
        assert!(!CompileBudget::new(Some(state.path())).is_over(&[7; 32], &driver(1)));
    }

    #[test]
    fn without_a_state_directory_nothing_is_kept() {
        let budget = CompileBudget::new(None);
        budget.remember(&[7; 32], &driver(1));
        assert!(!budget.is_over(&[7; 32], &driver(1)));
    }
}
