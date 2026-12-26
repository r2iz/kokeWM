// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads the gamma table a client hands over in a file. The read happens on the main loop, so
//! that a client may use its file again once its request was sent: only a file whose read
//! cannot wait for the client or another machine is read, and no more of it than the table.

use std::fs::{File, read_to_string};
use std::io;
use std::os::fd::{AsRawFd as _, OwnedFd};
use std::os::unix::fs::FileExt as _;

use rustix::fs::{FileType, fcntl_get_seals, fstat};

use crate::output::correction::GammaRamp;

/// The file systems (as in proc_pid_mountinfo(5)) on this machine's disks, whose reads wait
/// for no program (FUSE) and no other machine (NFS, SMB).
const ON_DISK: [&str; 9] = [
    "bcachefs", "btrfs", "ext2", "ext3", "ext4", "f2fs", "overlay", "xfs", "zfs",
];

/// Why a client's gamma table is not taken.
#[derive(Debug, thiserror::Error)]
pub(super) enum TableError {
    /// The file does not hold three channels of the steps granted.
    #[error("the gamma table has {found} bytes, not {expected}")]
    WrongSize { expected: u64, found: u64 },
    /// It is not a regular file, or one whose read may stall the compositor.
    #[error("the gamma table is not in a file that can be read without waiting")]
    MayStall,
    #[error("the gamma table cannot be read: {0}")]
    Unreadable(#[from] io::Error),
}

/// The ramp of `steps` steps in `fd`, from the start of the file whatever its offset: red's
/// steps, then green's, then blue's, each a native-endian u16.
pub(super) fn read(fd: OwnedFd, steps: u32) -> Result<GammaRamp, TableError> {
    if may_stall(&fd)? {
        return Err(TableError::MayStall);
    }
    let stat = fstat(&fd).map_err(io::Error::from)?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return Err(TableError::MayStall);
    }
    let expected = u64::from(steps) * 3 * 2;
    let found = u64::try_from(stat.st_size).unwrap_or(0);
    let wrong_size = |found| TableError::WrongSize { expected, found };
    if found != expected {
        return Err(wrong_size(found));
    }
    let mut bytes = vec![0; usize::try_from(expected).map_err(io::Error::other)?];
    File::from(fd)
        .read_exact_at(&mut bytes, 0)
        .map_err(|e| match e.kind() {
            // Truncated since.
            io::ErrorKind::UnexpectedEof => wrong_size(0),
            _ => TableError::Unreadable(e),
        })?;
    let (values, _) = bytes.as_chunks::<2>();
    let table: Vec<u16> = values.iter().map(|v| u16::from_ne_bytes(*v)).collect();
    GammaRamp::from_table(&table).ok_or(wrong_size(0))
}

/// Whether a read of `fd` may wait for a program or another machine, or is not known not to.
/// Only the kernel is asked: fstat(2) and statfs(2) may ask the file system, and wait as well.
fn may_stall(fd: &OwnedFd) -> io::Result<bool> {
    // Only a file in memory has seals (memfd_create, shm_open, tmpfs).
    if fcntl_get_seals(fd).is_ok() {
        return Ok(false);
    }
    let fdinfo = read_to_string(format!("/proc/self/fdinfo/{}", fd.as_raw_fd()))?;
    let mountinfo = read_to_string("/proc/self/mountinfo")?;
    let system = file_system(&fdinfo, &mountinfo);
    Ok(system.is_none_or(|system| !ON_DISK.contains(&system)))
}

/// The type of the file system that the file of `fdinfo` is on; `None` if it is on no mount
/// of `mountinfo` (a pipe, or a file of another mount namespace).
fn file_system<'a>(fdinfo: &str, mountinfo: &'a str) -> Option<&'a str> {
    let mount = fdinfo
        .lines()
        .find_map(|line| line.strip_prefix("mnt_id:"))?
        .trim();
    let line = mountinfo
        .lines()
        .find(|line| line.split(' ').next() == Some(mount))?;
    let (_, system) = line.split_once(" - ")?;
    system.split(' ').next()
}

#[cfg(test)]
mod tests {
    use rustix::fs::{MemfdFlags, SeekFrom, memfd_create, seek};
    use rustix::pipe::pipe;

    use super::*;

    fn file(bytes: &[u8]) -> OwnedFd {
        let fd = memfd_create("gamma-table", MemfdFlags::CLOEXEC).expect("a memfd");
        let file = File::from(fd);
        file.write_all_at(bytes, 0).expect("the table is written");
        file.into()
    }

    fn bytes(table: &[u16]) -> Vec<u8> {
        table.iter().flat_map(|v| v.to_ne_bytes()).collect()
    }

    #[test]
    fn a_table_is_read_from_its_start_whatever_the_offset() {
        let table = [0, 1000, 10, 2000, 20, 65535];
        let fd = file(&bytes(&table));
        seek(&fd, SeekFrom::End(0)).expect("an offset");

        let ramp = read(fd, 2).expect("a ramp");

        assert_eq!(ramp, GammaRamp::from_table(&table).unwrap());
    }

    /// The XML: the file has three times the gamma size, no less and no more.
    #[test]
    fn a_table_of_another_size_is_refused_as_such() {
        for len in [0, 5, 11, 13, 4096] {
            let refused = read(file(&vec![0; len]), 2).expect_err("a wrong size");
            assert!(
                matches!(refused, TableError::WrongSize { expected: 12, found } if found == len as u64),
                "{len}: {refused:?}"
            );
        }
    }

    /// A pipe nobody writes to would hold the loop back for ever.
    #[test]
    fn a_pipe_is_refused_without_reading_it() {
        let (reader, _writer) = pipe().expect("a pipe");
        assert!(matches!(read(reader, 2), Err(TableError::MayStall)));
    }

    /// Its size is wrong, which only a file that may be read is told.
    #[test]
    fn a_file_on_a_disk_may_be_read() {
        let on_disk = File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));

        let refused = read(on_disk.expect("the manifest").into(), 2);

        assert!(
            matches!(refused, Err(TableError::WrongSize { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn a_files_file_system_is_its_mounts() {
        const MOUNTS: &str = "\
28 1 0:24 / / rw,relatime shared:1 - btrfs /dev/dm-1 rw,ssd
301 28 0:61 / /mnt/a\\040-\\040b rw master:3 - fuse.sshfs host:/ rw,user_id=1000
30 28 0:62 / /srv/nfs rw - nfs4 server:/ rw,hard
";
        let on = |mount: u32| {
            let fdinfo = format!("pos:\t0\nflags:\t0100002\nmnt_id:\t{mount}\nino:\t7\n");
            file_system(&fdinfo, MOUNTS)
        };

        assert_eq!(on(28), Some("btrfs"));
        assert_eq!(on(301), Some("fuse.sshfs"));
        assert_eq!(on(30), Some("nfs4"));
        assert_eq!(on(3), None, "no prefix of another's id");
        assert_eq!(file_system("pos:\t0\n", MOUNTS), None);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_told_apart_from_a_wrong_size() {
        let path = std::env::temp_dir().join(format!("gamma-table-{}", std::process::id()));
        std::fs::write(&path, [0; 12]).expect("a file");
        let write_only = File::options().write(true).open(&path).expect("the file");
        std::fs::remove_file(&path).expect("the file goes");

        let refused = read(write_only.into(), 2);

        assert!(
            matches!(refused, Err(TableError::Unreadable(_))),
            "{refused:?}"
        );
    }
}
