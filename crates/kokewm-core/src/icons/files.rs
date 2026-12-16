// SPDX-License-Identifier: GPL-3.0-or-later
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const MAX_INI_BYTES: u64 = 1024 * 1024;

const O_NONBLOCK: i32 = if cfg!(any(
    target_arch = "mips",
    target_arch = "mips32r6",
    target_arch = "mips64",
    target_arch = "mips64r6"
)) {
    0x80
} else if cfg!(any(target_arch = "sparc", target_arch = "sparc64")) {
    0x4000
} else {
    0x800
};

pub(super) fn read_regular(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > limit {
        return None;
    }
    // A regular path can be replaced with a FIFO between metadata and open.
    let file = File::options()
        .read(true)
        .custom_flags(O_NONBLOCK)
        .open(path)
        .ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > limit {
        return None;
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

pub(super) fn read_ini(path: &Path) -> Option<String> {
    String::from_utf8(read_regular(path, MAX_INI_BYTES)?).ok()
}

/// Yields the group, key and raw value for each INI entry.
pub(super) fn ini_entries(text: &str) -> impl Iterator<Item = (&str, &str, &str)> {
    let mut group = None;
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(move |line| {
            let line = line.trim();
            if line.starts_with('#') {
                return None;
            }
            if let Some(name) = line
                .strip_prefix('[')
                .and_then(|line| line.strip_suffix(']'))
            {
                group = Some(name);
                return None;
            }
            let (key, value) = line.split_once('=')?;
            Some((group?, key.trim(), value.trim()))
        })
}
