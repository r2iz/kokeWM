// SPDX-License-Identifier: GPL-3.0-or-later
//! The record of the defaults copied (m3-plan 3 の 34, 36, 39), in the state directory's
//! `defaults/`: `manifest.toml` says, for each module copied, the package and the SDK's API
//! it came from and the sha256 of each of its files, and `pristine/` keeps the module as it
//! was copied (for the three-way update of later milestones). The record is locked while it
//! is open (`flock` of `.lock` beside it) and read once the lock is taken, so that two
//! kokeWMs of one state directory copy one after the other and neither loses the other's
//! record or pristine copy (CP-M3-1a's D4-02).

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::fs::{FlockOperation, OFlags, flock};
use serde::{Deserialize, Serialize};

use super::copy::{self, Staged};
use super::{DefaultsError, Origin, io_error};

/// The record's file, in its directory.
const MANIFEST_FILE: &str = "manifest.toml";
/// The directory of the pristine copies, in the record's.
const PRISTINE_DIR: &str = "pristine";
/// The format of `manifest.toml` this kokeWM writes and reads.
const FORMAT: u32 = 1;
/// How many names the temporary file of a save is tried under before giving up.
const TEMPORARY_TRIES: u32 = 64;
/// The largest `manifest.toml` (or `skel.toml`) read.
const MAX_SIZE: u64 = 1 << 20;
/// The lock of the record, in its directory.
const LOCK_FILE: &str = ".lock";
/// How often an open tries the lock while another kokeWM holds the record, and how long it
/// waits between two tries: some 2 s in all.
const LOCK_TRIES: u32 = 200;
const LOCK_RETRY: Duration = Duration::from_millis(10);

/// The record of the modules copied, as it is in its directory, locked until it is dropped.
#[derive(Debug)]
pub(crate) struct Manifest {
    dir: PathBuf,
    file: ManifestFile,
    /// The record's lock, held.
    _lock: fs::File,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestFile {
    format: u32,
    #[serde(default)]
    module: BTreeMap<String, ModuleRecord>,
}

/// One module copied.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModuleRecord {
    package: String,
    sdk_api: u32,
    /// The path of each file under the directory copied into, and its sha256.
    files: BTreeMap<String, String>,
}

impl Manifest {
    /// The record in `dir` (the state directory's `defaults/`, made if missing), locked: empty
    /// when there is none yet. A record that cannot be read or locked (another kokeWM holds it
    /// past [`LOCK_TRIES`]) fails, so that nothing is copied again.
    pub(crate) fn open(dir: &Path) -> Result<Self, DefaultsError> {
        let lock = lock(dir)?;
        let path = dir.join(MANIFEST_FILE);
        let file = match read_small_text(&path) {
            Ok(text) => {
                let file: ManifestFile =
                    toml::from_str(&text).map_err(|e| DefaultsError::Invalid {
                        path: path.clone(),
                        message: e.message().to_owned(),
                    })?;
                if file.format != FORMAT {
                    return Err(DefaultsError::Invalid {
                        path,
                        message: format!("format {} is not this kokeWM's ({FORMAT})", file.format),
                    });
                }
                file
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => ManifestFile {
                format: FORMAT,
                module: BTreeMap::new(),
            },
            Err(e) => return Err(io_error(&path, e)),
        };
        Ok(Self {
            dir: dir.to_owned(),
            file,
            _lock: lock,
        })
    }

    /// Whether `module` was copied once.
    pub(crate) fn copied(&self, module: &str) -> bool {
        self.file.module.contains_key(module)
    }

    /// Keeps `staged`, the module `module` as it was staged to be placed, as its pristine
    /// copy (replacing an earlier one, which no record names): the pristine copy is the copy
    /// placed, file for file, whatever happened to the original meanwhile.
    pub(super) fn keep_pristine(&self, module: &str, staged: &Staged) -> Result<(), DefaultsError> {
        let pristine = self.dir.join(PRISTINE_DIR);
        fs::create_dir_all(&pristine).map_err(|e| io_error(&pristine, e))?;
        let kept = copy::stage(&staged.path(), &pristine, module)?;
        let earlier = pristine.join(module);
        match fs::symlink_metadata(&earlier) {
            Ok(meta) if meta.is_dir() => fs::remove_dir_all(&earlier),
            Ok(_) => fs::remove_file(&earlier),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
        .map_err(|e| io_error(&earlier, e))?;
        if kept.place()? {
            Ok(())
        } else {
            Err(io_error(
                &earlier,
                io::Error::new(io::ErrorKind::AlreadyExists, "made again meanwhile"),
            ))
        }
    }

    /// Records the module `module`, copied from `origin` with `files`, and saves the record.
    pub(super) fn record(
        &mut self,
        module: &str,
        origin: &Origin,
        files: &BTreeMap<String, String>,
    ) -> Result<(), DefaultsError> {
        self.file.module.insert(
            module.to_owned(),
            ModuleRecord {
                package: origin.package.clone(),
                sdk_api: origin.sdk_api,
                files: files.clone(),
            },
        );
        let saved = self.save();
        if saved.is_err() {
            self.file.module.remove(module);
        }
        saved
    }

    /// Writes `manifest.toml` whole: into a new file beside it, synced, then renamed over it.
    fn save(&self) -> Result<(), DefaultsError> {
        let path = self.dir.join(MANIFEST_FILE);
        let text = toml::to_string(&self.file).map_err(|e| DefaultsError::Invalid {
            path: path.clone(),
            message: e.to_string(),
        })?;
        let (tmp, mut file) = self.new_temporary().map_err(|e| io_error(&path, e))?;
        let written = file
            .write_all(b"# The defaults kokeWM copied (m3-plan K2); kokeWM writes this file.\n")
            .and_then(|()| file.write_all(text.as_bytes()))
            .and_then(|()| file.sync_all())
            .and_then(|()| fs::rename(&tmp, &path));
        if let Err(e) = written {
            let _ = fs::remove_file(&tmp);
            return Err(io_error(&path, e));
        }
        // The copy's placing is already durable: a record lost to a crash would let a module
        // the user removes later be copied again.
        fs::File::open(&self.dir)
            .and_then(|dir| dir.sync_all())
            .map_err(|e| io_error(&self.dir, e))
    }

    /// A new file of the owner's only beside `manifest.toml`, under a name nothing had: what
    /// is at a name tried (a link, a FIFO, a file a crashed kokeWM of the same PID left) is
    /// neither opened nor written through, and the next name is tried.
    fn new_temporary(&self) -> io::Result<(PathBuf, fs::File)> {
        let pid = std::process::id();
        for n in 0..TEMPORARY_TRIES {
            let tmp = self.dir.join(format!(".{MANIFEST_FILE}.{pid}-{n}"));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .custom_flags(OFlags::NOFOLLOW.bits().cast_signed())
                .open(&tmp)
            {
                Ok(file) => return Ok((tmp, file)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "no free name for the record's temporary file",
        ))
    }
}

/// Takes the lock of the record in `dir` (made if missing): `.lock`, opened without following
/// a link, and `flock`ed. Returns the open lock, which holds it until it is closed.
fn lock(dir: &Path) -> Result<fs::File, DefaultsError> {
    fs::create_dir_all(dir).map_err(|e| io_error(dir, e))?;
    let path = dir.join(LOCK_FILE);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(OFlags::NOFOLLOW.bits().cast_signed())
        .open(&path)
        .map_err(|e| io_error(&path, e))?;
    let mut tries = 0;
    loop {
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(file),
            Err(rustix::io::Errno::WOULDBLOCK) if tries < LOCK_TRIES => {
                tries += 1;
                std::thread::sleep(LOCK_RETRY);
            }
            Err(e) => return Err(io_error(&path, e.into())),
        }
    }
}

/// The UTF-8 text of the regular file `path`, of at most 1 MiB, opened without blocking (a
/// FIFO in its place would wait for a writer) and without following a link.
pub(super) fn read_small_text(path: &Path) -> io::Result<String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NONBLOCK | OFlags::NOFOLLOW).bits().cast_signed())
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
