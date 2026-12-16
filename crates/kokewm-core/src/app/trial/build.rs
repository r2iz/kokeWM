// SPDX-License-Identifier: GPL-3.0-or-later
//! Which build this is, for the trial markers (ADR-027 decision 13, J-655): proven and
//! quarantined effects are a build's. The ID built in (`KOKEWM_BUILD_ID`, which
//! `scripts/tty-run.sh --build-id` makes from the source tree) when there is one; a cargo
//! build has none (`unknown`), and every development build would share it, so the running
//! executable's stamp stands in: its device, inode, size and modification time, which a new
//! build of it changes.

use std::io;
use std::os::unix::fs::MetadataExt as _;

use super::records::is_build_id;

/// What a build without an ID of its own is built with.
pub(crate) const UNKNOWN: &str = "unknown";

/// A build's ID: printable ASCII without spaces, at most 128 bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BuildId(String);

/// The running executable's file, as the trial markers tell builds apart.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExeStamp {
    pub(crate) dev: u64,
    pub(crate) ino: u64,
    pub(crate) size: u64,
    pub(crate) mtime: i64,
    pub(crate) mtime_nsec: i64,
}

impl ExeStamp {
    /// The stamp of the running executable (`/proc/self/exe`).
    pub(crate) fn of_self() -> io::Result<Self> {
        let meta = std::fs::metadata("/proc/self/exe")?;
        Ok(Self {
            dev: meta.dev(),
            ino: meta.ino(),
            size: meta.size(),
            mtime: meta.mtime(),
            mtime_nsec: meta.mtime_nsec(),
        })
    }
}

impl BuildId {
    /// The ID of a build built with `built_in`: that, unless it is [`UNKNOWN`] or no ID
    /// (a space, a control character, too long: logged), else the executable's stamp from
    /// `exe`. `None` if neither is to be had (logged): no trial can then be told apart.
    pub(crate) fn of(built_in: &str, exe: impl FnOnce() -> io::Result<ExeStamp>) -> Option<Self> {
        if built_in != UNKNOWN {
            if is_build_id(built_in) {
                return Some(Self(built_in.into()));
            }
            tracing::warn!(
                build = built_in.escape_debug().to_string(),
                "the build's ID cannot name the trial markers' build; using the executable's stamp"
            );
        }
        match exe() {
            Ok(s) => Some(Self(format!(
                "exe-{:x}-{:x}-{}-{}.{:09}",
                s.dev, s.ino, s.size, s.mtime, s.mtime_nsec
            ))),
            Err(e) => {
                tracing::warn!(%e, "cannot stamp the executable for the trial markers");
                None
            }
        }
    }

    /// The ID.
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::{BuildId, ExeStamp, UNKNOWN};

    const STAMP: ExeStamp = ExeStamp {
        dev: 0x10303,
        ino: 0xabc,
        size: 123_456,
        mtime: 1_791_000_000,
        mtime_nsec: 5,
    };

    fn no_exe() -> io::Result<ExeStamp> {
        Err(io::Error::from(io::ErrorKind::NotFound))
    }

    #[test]
    fn the_built_in_id_is_used() {
        let id = BuildId::of("a1b2c3d4e5f6-0123456789ab-ba9876543210", no_exe).unwrap();
        assert_eq!(id.as_str(), "a1b2c3d4e5f6-0123456789ab-ba9876543210");
    }

    /// A cargo build (`unknown`), and an ID that cannot name a build, are told apart by the
    /// executable's stamp; without one, there is no ID.
    #[test]
    fn without_an_id_the_executables_stamp_stands_in() {
        let stamped = "exe-10303-abc-123456-1791000000.000000005";
        assert_eq!(
            BuildId::of(UNKNOWN, || Ok(STAMP)).unwrap().as_str(),
            stamped
        );
        assert_eq!(BuildId::of("a b", || Ok(STAMP)).unwrap().as_str(), stamped);
        assert_eq!(BuildId::of("", || Ok(STAMP)).unwrap().as_str(), stamped);
        assert_eq!(BuildId::of(UNKNOWN, no_exe), None);
        let rebuilt = ExeStamp {
            mtime_nsec: 6,
            ..STAMP
        };
        assert_ne!(
            BuildId::of(UNKNOWN, || Ok(rebuilt)),
            BuildId::of(UNKNOWN, || Ok(STAMP))
        );
    }

    /// The test binary itself has a stamp.
    #[test]
    fn the_running_executable_has_a_stamp() {
        let stamp = ExeStamp::of_self().expect("/proc/self/exe");
        assert!(stamp.size > 0);
    }
}
