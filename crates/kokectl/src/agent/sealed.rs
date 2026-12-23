// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads a memory file that another process handed over, once nothing can change it anymore.

use std::os::fd::AsFd;

use rustix::fs::{SealFlags, fcntl_get_seals, fstat};
use rustix::io::{pread, retry_on_intr};

/// The file can neither shrink while it is read nor be written to, for good.
const SEALS: SealFlags = SealFlags::SHRINK
    .union(SealFlags::GROW)
    .union(SealFlags::WRITE)
    .union(SealFlags::SEAL);

/// All of `file`, if it is a memory file of `size` bytes under [`SEALS`]. Its offset, which it
/// shares with the process it came from, is neither used nor moved.
pub(crate) fn read(file: impl AsFd, size: usize) -> Option<Vec<u8>> {
    // First, so that its length is final. Anything that is no memory file has no seals.
    if !fcntl_get_seals(&file).ok()?.contains(SEALS) {
        return None;
    }
    if u64::try_from(fstat(&file).ok()?.st_size) != Ok(size as u64) {
        return None;
    }
    let mut bytes = vec![0; size];
    let mut read = 0;
    while read < size {
        match retry_on_intr(|| pread(&file, &mut bytes[read..], read as u64)) {
            Ok(more) if more > 0 => read += more,
            _ => return None,
        }
    }
    Some(bytes)
}

#[cfg(test)]
pub(super) mod tests {
    use std::fs::File;
    use std::io::{Seek as _, Write as _};

    use rustix::fs::{MemfdFlags, fcntl_add_seals, memfd_create};

    use super::*;

    /// A memory file of `bytes` under `seals`, its offset at the end.
    pub(crate) fn file(bytes: &[u8], seals: SealFlags) -> File {
        let flags = MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
        let mut file = File::from(memfd_create("kokectl-sealed-test", flags).unwrap());
        file.write_all(bytes).unwrap();
        fcntl_add_seals(&file, seals).unwrap();
        file
    }

    #[test]
    fn a_sealed_file_is_read_whole_wherever_its_offset_is() {
        let bytes: Vec<u8> = (0..300_000_u32).map(|n| n as u8).collect();
        let mut file = file(&bytes, SEALS);
        assert_eq!(read(&file, bytes.len()), Some(bytes.clone()));
        assert_eq!(file.stream_position().unwrap(), bytes.len() as u64);
    }

    #[test]
    fn a_file_that_can_change_or_has_another_length_is_not_read() {
        for missing in [
            SealFlags::SHRINK,
            SealFlags::GROW,
            SealFlags::WRITE,
            SealFlags::SEAL,
        ] {
            assert_eq!(read(file(b"image", SEALS - missing), 5), None);
        }
        let sealed = file(b"image", SEALS);
        assert_eq!(read(&sealed, 4), None);
        assert_eq!(read(&sealed, 6), None);
        assert_eq!(read(&sealed, 5), Some(b"image".to_vec()));
        assert_eq!(read(File::open("/dev/zero").unwrap(), 5), None);
        let (_writer, pipe) = std::io::pipe().map(|(r, w)| (w, r)).unwrap();
        assert_eq!(read(pipe, 5), None, "without waiting for bytes");
    }
}
