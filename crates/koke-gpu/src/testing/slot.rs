// SPDX-License-Identifier: GPL-3.0-or-later
//! The machine-wide GPU slot: at most two GPU tests run at once on this machine, however
//! many test runs are active.

use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;
use std::time::Duration;

/// The environment variable naming the lock directory (set by `scripts/check-gpu.sh`).
const LOCK_DIR_VAR: &str = "KOKEWM_LOCK_DIR";
const SLOT_FILES: [&str; 2] = ["gpu-0.lock", "gpu-1.lock"];
/// While this file is in the lock directory, no slot is given (m3-plan 3 の 42): the user
/// touches it for VR, a stream or a call, which a GPU test could slow down or, hanging the
/// GPU, take down.
const NO_GPU: &str = "no-gpu";
const RETRY_INTERVAL: Duration = Duration::from_millis(100);
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(600);

/// One of the two machine-wide GPU slots: `gpu-0.lock` or `gpu-1.lock` in the lock
/// directory, held with `flock`. Dropping it (or the process dying) releases the slot.
#[derive(Debug)]
pub struct GpuSlot {
    _lock: File,
}

impl GpuSlot {
    /// Takes a slot in `$KOKEWM_LOCK_DIR`, waiting up to 10 minutes.
    ///
    /// # Panics
    /// If `KOKEWM_LOCK_DIR` is unset (GPU tests run through `scripts/check-gpu.sh`), if
    /// it holds `no-gpu`, or if no slot frees up in time.
    pub fn acquire() -> Self {
        let Some(dir) = std::env::var_os(LOCK_DIR_VAR) else {
            panic!("{LOCK_DIR_VAR} is not set: run GPU tests through scripts/check-gpu.sh");
        };
        let dir = Path::new(&dir);
        Self::acquire_in(dir, ACQUIRE_TIMEOUT)
            .unwrap_or_else(|e| panic!("cannot take a GPU slot in {}: {e}", dir.display()))
    }

    /// Takes a free slot in `dir`, retrying every 100 ms for up to `wait`. Fails at once,
    /// also while waiting, when `dir` holds `no-gpu`.
    pub fn acquire_in(dir: &Path, wait: Duration) -> Result<Self, io::Error> {
        let retries = wait.as_millis().div_ceil(RETRY_INTERVAL.as_millis());
        for retry in 0..=retries {
            let no_gpu = dir.join(NO_GPU);
            if no_gpu.exists() {
                return Err(io::Error::other(format!(
                    "{} is there (the user's VR, stream or call): no GPU test starts until it \
                     is removed",
                    no_gpu.display()
                )));
            }
            if let Some(lock) = take_free_slot(dir)? {
                if retry > 0 {
                    eprintln!(
                        "GpuSlot: waited {} ms for a GPU slot in {}",
                        retry * RETRY_INTERVAL.as_millis(),
                        dir.display()
                    );
                }
                return Ok(Self { _lock: lock });
            }
            if retry < retries {
                std::thread::sleep(RETRY_INTERVAL);
            }
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!(
                "both GPU slots in {} stayed taken for {wait:?}; other GPU tests are running",
                dir.display()
            ),
        ))
    }
}

/// One attempt to lock any slot file of `dir` without blocking.
fn take_free_slot(dir: &Path) -> io::Result<Option<File>> {
    for name in SLOT_FILES {
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(name))?;
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => return Err(e),
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::GpuSlot;

    #[test]
    fn gpu_slot_lock_limits_to_two() {
        let dir = tempfile::tempdir().expect("a temporary lock directory");

        let first = GpuSlot::acquire_in(dir.path(), Duration::ZERO).expect("slot 0 is free");
        let second = GpuSlot::acquire_in(dir.path(), Duration::ZERO).expect("slot 1 is free");
        let third = GpuSlot::acquire_in(dir.path(), Duration::ZERO);
        assert!(
            third.is_err(),
            "a third slot must not be granted: {third:?}"
        );

        drop(first);
        let again = GpuSlot::acquire_in(dir.path(), Duration::ZERO)
            .expect("a released slot can be taken again");
        drop((second, again));
    }

    /// m3-plan 3 の 42: while `no-gpu` is in the lock directory (the user touches it for VR,
    /// a stream or a call), no slot is given, also to a test already waiting for one, and
    /// the error names the file.
    #[test]
    fn a_no_gpu_file_refuses_every_slot() {
        let dir = tempfile::tempdir().expect("a temporary lock directory");
        std::fs::write(dir.path().join("no-gpu"), "").unwrap();

        let refused = GpuSlot::acquire_in(dir.path(), Duration::ZERO);

        let e = refused.expect_err("no slot while no-gpu is there");
        assert!(e.to_string().contains("no-gpu"), "{e}");

        std::fs::remove_file(dir.path().join("no-gpu")).unwrap();
        let first = GpuSlot::acquire_in(dir.path(), Duration::ZERO).expect("slot 0 is free");
        let second = GpuSlot::acquire_in(dir.path(), Duration::ZERO).expect("slot 1 is free");
        let path = dir.path().join("no-gpu");
        let touched = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            std::fs::write(path, "").unwrap();
        });
        let waiting = GpuSlot::acquire_in(dir.path(), Duration::from_secs(5));
        touched.join().expect("the touching thread does not panic");
        let e = waiting.expect_err("the wait ends at no-gpu");
        assert!(e.to_string().contains("no-gpu"), "{e}");
        drop((first, second));
    }

    #[test]
    fn gpu_slot_waits_for_a_release() {
        let dir = tempfile::tempdir().expect("a temporary lock directory");
        let first = GpuSlot::acquire_in(dir.path(), Duration::ZERO).expect("slot 0 is free");
        let second = GpuSlot::acquire_in(dir.path(), Duration::ZERO).expect("slot 1 is free");

        let released = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            drop(first);
        });
        let waited = GpuSlot::acquire_in(dir.path(), Duration::from_secs(5));
        released
            .join()
            .expect("the releasing thread does not panic");

        assert!(waited.is_ok(), "{waited:?}");
        drop(second);
    }
}
