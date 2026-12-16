// SPDX-License-Identifier: GPL-3.0-or-later
//! How `config.toml` is read (`app::dirs` says where it is).

use std::fs::OpenOptions;
use std::io::{self, Read as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use rustix::fs::OFlags;

use super::{Config, ConfigError};

/// The file of the configuration, in its directory.
pub(crate) const CONFIG_FILE: &str = "config.toml";
/// The largest `config.toml` read.
const MAX_SIZE: u64 = 1 << 20;

/// A `config.toml` that cannot be used.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LoadError {
    #[error("cannot read {}: {source}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("{} is not used: {error}", path.display())]
    Invalid { path: PathBuf, error: ConfigError },
}

/// Reads and parses `config.toml` in `dir`: `None` if there is none (nor `dir`).
pub(crate) fn load(dir: &Path) -> Result<Option<Config>, LoadError> {
    let path = dir.join(CONFIG_FILE);
    let text = match read_text(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(LoadError::Read { path, source }),
    };
    super::parse(&text)
        .map(Some)
        .map_err(|error| LoadError::Invalid { path, error })
}

/// The UTF-8 text of the regular file `path`, of at most [`MAX_SIZE`] bytes. The file is
/// opened without blocking: a FIFO in its place would wait for a writer.
fn read_text(path: &Path) -> io::Result<String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(OFlags::NONBLOCK.bits().cast_signed())
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_SIZE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "larger than 1 MiB",
        ));
    }
    String::from_utf8(bytes).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not UTF-8"))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{CONFIG_FILE, LoadError, load};
    use crate::config::ConfigError;

    #[test]
    fn a_missing_file_or_directory_is_no_configuration() {
        let dir = tempfile::tempdir().expect("a directory");
        assert!(load(dir.path()).expect("nothing to read").is_none());
        assert!(
            load(&dir.path().join("absent"))
                .expect("nothing to read")
                .is_none()
        );
        std::os::unix::fs::symlink("nowhere.toml", dir.path().join(CONFIG_FILE))
            .expect("a dangling link");
        assert!(load(dir.path()).expect("nothing to read").is_none());
    }

    #[test]
    fn a_file_is_read_and_parsed() {
        let dir = tempfile::tempdir().expect("a directory");
        fs::write(dir.path().join(CONFIG_FILE), "[cursor]\nsize = 32\n").expect("written");
        let config = load(dir.path()).expect("valid").expect("present");
        assert_eq!(config.cursor.size, Some(32));

        fs::write(dir.path().join(CONFIG_FILE), "[cursor]\nsize = 0\n").expect("written");
        let Err(LoadError::Invalid { path, error }) = load(dir.path()) else {
            panic!("an invalid configuration");
        };
        assert_eq!(path, dir.path().join(CONFIG_FILE));
        assert!(matches!(error, ConfigError::Invalid(p) if p.len() == 1));
    }

    #[test]
    fn what_is_not_a_regular_utf8_file_cannot_be_read() {
        let dir = tempfile::tempdir().expect("a directory");
        let file = dir.path().join(CONFIG_FILE);
        fs::create_dir(&file).expect("a directory in its place");
        assert!(matches!(load(dir.path()), Err(LoadError::Read { .. })));
        fs::remove_dir(&file).expect("removed");

        // A FIFO would block a plain open until a writer came.
        rustix::fs::mknodat(
            rustix::fs::CWD,
            &file,
            rustix::fs::FileType::Fifo,
            rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
            0,
        )
        .expect("a FIFO");
        assert!(matches!(load(dir.path()), Err(LoadError::Read { .. })));
        fs::remove_file(&file).expect("removed");

        fs::write(&file, b"a = \"\xff\"\n").expect("written");
        assert!(matches!(load(dir.path()), Err(LoadError::Read { .. })));

        fs::write(&file, vec![b'#'; 2 << 20]).expect("written");
        assert!(
            matches!(load(dir.path()), Err(LoadError::Read { .. })),
            "more than 1 MiB"
        );
    }
}
