// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads the gamma table a client hands over in a file. The read happens on the main loop, so
//! that a client may use its file again once its request was sent: only what can be read
//! without waiting for a disk, the client or another machine is read, and no more of it than
//! the table.

use std::fs::read_to_string;
use std::io::{self, IoSliceMut};
use std::os::fd::{AsRawFd as _, OwnedFd};

use rustix::fs::{FileType, fcntl_get_seals, fstat};
use rustix::io::{Errno, ReadWriteFlags, preadv2};

use crate::output::correction::GammaRamp;

/// The file systems (as in proc_pid_mountinfo(5)) on this machine's disks, where asking for a
/// file's size, or for what of it is in memory, waits for no program (FUSE) and no other
/// machine (NFS, SMB). An overlay's files may be on any of these.
const ON_DISK: [&str; 8] = [
    "bcachefs", "btrfs", "ext2", "ext3", "ext4", "f2fs", "xfs", "zfs",
];

/// How a file is read without waiting.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Reading {
    /// It is in memory: read as any file.
    Memory,
    /// It is on a disk: only what of it is in memory too, as what was just written is.
    Cached,
}

/// Why a client's gamma table is not taken.
#[derive(Debug, thiserror::Error)]
pub(super) enum TableError {
    /// The file does not hold three channels of the steps granted.
    #[error("the gamma table has {found} bytes, not {expected}")]
    WrongSize { expected: u64, found: u64 },
    /// It is not a regular file, or the read of it could stall the compositor.
    #[error("the gamma table is not in a file that can be read without waiting")]
    MayStall,
    #[error("the gamma table cannot be read: {0}")]
    Unreadable(#[from] io::Error),
}

/// The ramp of `steps` steps in `fd`, from the start of the file whatever its offset: red's
/// steps, then green's, then blue's, each a native-endian u16.
pub(super) fn read(fd: OwnedFd, steps: u32) -> Result<GammaRamp, TableError> {
    let reading = Reading::of(&fd)?.ok_or(TableError::MayStall)?;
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
    fill(&mut bytes, |rest, at| reading.read_at(&fd, rest, at))?;
    let (values, _) = bytes.as_chunks::<2>();
    let table: Vec<u16> = values.iter().map(|v| u16::from_ne_bytes(*v)).collect();
    GammaRamp::from_table(&table).ok_or(wrong_size(0))
}

/// Fills `bytes` from the start of a file with `read`, which reads what it can at an offset
/// without waiting.
fn fill(
    bytes: &mut [u8],
    mut read: impl FnMut(&mut [u8], u64) -> rustix::io::Result<usize>,
) -> Result<(), TableError> {
    let expected = bytes.len() as u64;
    let mut found = 0;
    while found < bytes.len() {
        match read(&mut bytes[found..], found as u64) {
            // Truncated since.
            Ok(0) => {
                let found = found as u64;
                return Err(TableError::WrongSize { expected, found });
            }
            Ok(more) => found += more,
            Err(Errno::INTR) => {}
            // The rest is on the disk alone, or the file system does not tell.
            Err(Errno::AGAIN | Errno::OPNOTSUPP) => return Err(TableError::MayStall),
            Err(e) => return Err(TableError::Unreadable(e.into())),
        }
    }
    Ok(())
}

impl Reading {
    /// How `fd` is read; `None` if a read may wait for a program or another machine, or is not
    /// known not to. Only the kernel is asked: fstat(2) and statfs(2) may ask the file system,
    /// and wait as well.
    fn of(fd: &OwnedFd) -> io::Result<Option<Self>> {
        // Only a file in memory has seals (memfd_create, shm_open, tmpfs).
        if fcntl_get_seals(fd).is_ok() {
            return Ok(Some(Self::Memory));
        }
        let fdinfo = read_to_string(format!("/proc/self/fdinfo/{}", fd.as_raw_fd()))?;
        let mountinfo = read_to_string("/proc/self/mountinfo")?;
        Ok(file_system(&fdinfo, &mountinfo).and_then(Self::on))
    }

    /// How a file without seals on a file system of this type is read.
    fn on(system: &str) -> Option<Self> {
        ON_DISK.contains(&system).then_some(Self::Cached)
    }

    /// Reads into `bytes` what `fd` has at `at`, as far as that waits for nothing.
    fn read_at(self, fd: &OwnedFd, bytes: &mut [u8], at: u64) -> rustix::io::Result<usize> {
        let flags = match self {
            // A file system in memory does not know the flag.
            Self::Memory => ReadWriteFlags::empty(),
            Self::Cached => ReadWriteFlags::NOWAIT,
        };
        preadv2(fd, &mut [IoSliceMut::new(bytes)], at, flags)
    }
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
    use std::fs::File;
    use std::os::unix::fs::FileExt as _;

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

    /// Read ahead by the kernel or not, the bytes are the file's or none.
    #[test]
    fn a_file_on_a_disk_is_read_as_far_as_it_is_in_memory() {
        let manifest = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let fd: OwnedFd = File::open(path).expect("the manifest").into();
        let mut bytes = vec![0; manifest.len()];

        let read = fill(&mut bytes, |rest, at| {
            Reading::Cached.read_at(&fd, rest, at)
        });

        match read {
            Ok(()) => assert_eq!(bytes, manifest),
            Err(e) => assert!(matches!(e, TableError::MayStall), "{e:?}"),
        }
    }

    /// The read is one that does not wait: a file system that cannot tell (this one makes its
    /// files as they are read) refuses it.
    #[test]
    fn a_file_whose_file_system_tells_nothing_of_the_memory_is_not_read() {
        let made: OwnedFd = File::open("/proc/self/status").expect("a file").into();
        assert_eq!(
            Reading::Cached.read_at(&made, &mut [0], 0),
            Err(Errno::OPNOTSUPP)
        );
    }

    /// Its rest would have to come from a slow or sleeping disk first.
    #[test]
    fn a_table_that_is_not_all_in_memory_is_refused_without_waiting() {
        for (in_memory, errno) in [(0, Errno::AGAIN), (4, Errno::AGAIN), (0, Errno::OPNOTSUPP)] {
            let mut reads = 0;
            let refused = fill(&mut [0; 12], |rest, at| {
                reads += 1;
                match usize::try_from(at).expect("an offset") {
                    at if at < in_memory => Ok(rest.len().min(in_memory - at)),
                    _ => Err(errno),
                }
            });
            assert!(
                matches!(refused, Err(TableError::MayStall)),
                "{in_memory} bytes, then {errno}: {refused:?}"
            );
            assert_eq!(
                reads,
                1 + usize::from(in_memory > 0),
                "it is not asked again"
            );
        }
    }

    #[test]
    fn a_table_read_in_parts_is_whole() {
        let file: Vec<u8> = (0..12).collect();
        let mut interrupted = false;
        let mut bytes = [0; 12];
        fill(&mut bytes, |rest, at| {
            if at == 5 && !std::mem::replace(&mut interrupted, true) {
                return Err(Errno::INTR);
            }
            let at = usize::try_from(at).expect("an offset");
            let some = rest.len().min(5);
            rest[..some].copy_from_slice(&file[at..at + some]);
            Ok(some)
        })
        .expect("the table");
        assert_eq!(bytes[..], file);
        assert!(interrupted);
    }

    #[test]
    fn a_table_cut_short_since_its_size_was_asked_is_refused_as_such() {
        let refused = fill(&mut [0; 12], |_, at| Ok(if at < 8 { 4 } else { 0 }));
        assert!(
            matches!(
                refused,
                Err(TableError::WrongSize {
                    expected: 12,
                    found: 8
                })
            ),
            "{refused:?}"
        );
    }

    /// An overlay's own files may be another machine's.
    #[test]
    fn only_a_local_disks_files_are_read_and_as_far_as_they_are_in_memory() {
        for system in ON_DISK {
            assert_eq!(Reading::on(system), Some(Reading::Cached), "{system}");
        }
        for system in [
            "overlay",
            "fuse.sshfs",
            "fuseblk",
            "nfs4",
            "cifs",
            "9p",
            "proc",
        ] {
            assert_eq!(Reading::on(system), None, "{system}");
        }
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
        let table = file(&[0; 12]);
        let path = format!("/proc/self/fd/{}", table.as_raw_fd());
        let write_only = File::options().write(true).open(path).expect("the file");

        let refused = read(write_only.into(), 2);

        assert!(
            matches!(refused, Err(TableError::Unreadable(_))),
            "{refused:?}"
        );
    }
}
