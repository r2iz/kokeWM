// SPDX-License-Identifier: GPL-3.0-or-later
//! The directory a window shot's file waits in until kokectl takes it (judgment-log 149.7,
//! plan D13: `$XDG_RUNTIME_DIR/kokewm-<display>-shots`), opened once and used through its
//! descriptor alone.
//!
//! - It is opened as a directory without following a link (made `0700` if absent) and checked
//!   on the open descriptor: a directory of kokeWM's user with nothing for its group or others
//!   ([`Spool::open`]). Every later operation is relative to that descriptor, so a directory
//!   put in its place after the open is never written through.
//! - A shot's file is `<ticket>.png` ([`Ticket`]), made new (never a file or a link already
//!   there) and `0600` ([`SpoolDir::create`]). The writer thread holds a [`SpoolDir`] to make
//!   it, and to remove it if the picture cannot be written.
//! - Every file written counts until it is gone, whether its shot's state was fetched or not
//!   (the spool keeps no such state): kokectl removes the file once it took it, and kokeWM 30 s
//!   after it was written ([`Spool::expire`]). A new shot is refused while 32 files (those of
//!   the shots under way counted as coming) or 256 MiB are there ([`Spool::admits`]), and a
//!   shot read back is written only while its files hold less than 256 MiB
//!   ([`Spool::has_room`]): the bytes of the files under way are known only once written, and
//!   one is written at a time, so the files pass 256 MiB by one picture at most (judgment-log
//!   149.11). The bytes of a file the writer is still writing are not counted yet (its bytes
//!   are the shot's in flight).
//! - Only names of a ticket's file are ever removed: at the start ([`Spool::clear`]: what a
//!   kokeWM before left, a crash's partial file too) and at each expiry.
//!
//! The runtime opens it beside the IPC socket once the socket listens (a live kokeWM of the
//! same display holds the socket, so the start's clear never empties its spool); the window
//! shots (`super::window`) write into it.

use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use koke_time::MonoTime;
use rustix::fs::{AtFlags, CWD, FileType, Mode, OFlags};
use rustix::io::Errno;
use rustix::process::Uid;

use super::tickets::Ticket;

/// The most bytes of the files in the spool (the runtime directory is usually memory;
/// inferred).
pub(crate) const SPOOL_MAX: u64 = 256 * 1024 * 1024;
/// The most files in the spool (inferred).
pub(crate) const SPOOL_FILES: usize = 32;
/// How long kokeWM keeps a file after it was written, fetched or not.
pub(crate) const FILE_LIFE: Duration = Duration::from_secs(30);
/// What a shot's file's name ends with after its ticket.
const SUFFIX: &str = ".png";

/// Why the spool cannot be used, or takes no more files.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SpoolError {
    /// The directory could not be made or opened.
    #[error("the spool {path} cannot be opened: {source}")]
    Open {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// What is at the spool's place is not kokeWM's own directory.
    #[error("the spool {path} is not kokeWM's own directory: {why}")]
    NotOwn { path: PathBuf, why: &'static str },
    /// The directory could not be read.
    #[error("the spool {path} cannot be read: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// [`SPOOL_FILES`] files or [`SPOOL_MAX`] bytes are in the spool.
    #[error(
        "the spool holds {files} files of {bytes} bytes: at most {SPOOL_FILES} files and {SPOOL_MAX} bytes"
    )]
    Full { files: usize, bytes: u64 },
}

/// The spool's directory, held open: what the writer thread makes and removes a shot's file
/// through (a clone of the loop's).
#[derive(Clone, Debug)]
pub(crate) struct SpoolDir {
    fd: Arc<OwnedFd>,
    path: Arc<Path>,
}

impl SpoolDir {
    /// Makes `ticket`'s file, new and `0600`: an error if anything is at its name (a link
    /// too: [`io::ErrorKind::AlreadyExists`]).
    pub(crate) fn create(&self, ticket: &Ticket) -> io::Result<File> {
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW;
        let flags = flags | OFlags::CLOEXEC;
        let mode = Mode::RUSR | Mode::WUSR;
        let fd = rustix::fs::openat(&*self.fd, file_name(ticket), flags, mode)?;
        Ok(File::from(fd))
    }

    /// Removes `ticket`'s file.
    pub(crate) fn remove(&self, ticket: &Ticket) -> io::Result<()> {
        Ok(rustix::fs::unlinkat(
            &*self.fd,
            file_name(ticket),
            AtFlags::empty(),
        )?)
    }

    /// Whether `ticket`'s file is gone (anything else at its name counts as there).
    fn is_gone(&self, ticket: &Ticket) -> bool {
        let seen = rustix::fs::statat(&*self.fd, file_name(ticket), AtFlags::SYMLINK_NOFOLLOW);
        matches!(seen, Err(Errno::NOENT))
    }

    /// Where `ticket`'s file is (for the reply that tells kokectl).
    pub(crate) fn path_of(&self, ticket: &Ticket) -> PathBuf {
        self.path.join(file_name(ticket))
    }
}

/// The spool: its directory, and the files written into it that are still there, each with
/// its bytes and when it was written.
#[derive(Debug)]
pub(crate) struct Spool {
    dir: SpoolDir,
    files: Vec<Written>,
}

#[derive(Debug)]
struct Written {
    ticket: Ticket,
    bytes: u64,
    at: MonoTime,
}

impl Spool {
    /// Opens the spool at `path`, made `0700` if absent: refused unless it is a directory
    /// (not a link to one) of `owner` (kokeWM's user) with nothing for its group or others.
    pub(crate) fn open(path: &Path, owner: Uid) -> Result<Self, SpoolError> {
        let opening = |errno: Errno| SpoolError::Open {
            path: path.to_owned(),
            source: errno.into(),
        };
        let not_own = |why| SpoolError::NotOwn {
            path: path.to_owned(),
            why,
        };
        match rustix::fs::mkdirat(CWD, path, Mode::RWXU) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(errno) => return Err(opening(errno)),
        }
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let fd =
            rustix::fs::openat(CWD, path, flags, Mode::empty()).map_err(|errno| match errno {
                Errno::LOOP => not_own("a symbolic link"),
                Errno::NOTDIR => not_own("not a directory"),
                errno => opening(errno),
            })?;
        let stat = rustix::fs::fstat(&fd).map_err(opening)?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::Directory {
            return Err(not_own("not a directory"));
        }
        if stat.st_uid != owner.as_raw() {
            return Err(not_own("another user's"));
        }
        if Mode::from_raw_mode(stat.st_mode).intersects(Mode::RWXG | Mode::RWXO) {
            return Err(not_own("open to its group or others"));
        }
        Ok(Self {
            dir: SpoolDir {
                fd: Arc::new(fd),
                path: path.into(),
            },
            files: Vec::new(),
        })
    }

    /// Its directory, for the writer thread.
    pub(crate) fn dir(&self) -> &SpoolDir {
        &self.dir
    }

    /// Removes every file of a ticket's name (at the start: what a kokeWM before left, a
    /// partial one too), and nothing else: no other name, no directory.
    pub(crate) fn clear(&mut self) -> Result<(), SpoolError> {
        let read = |errno: Errno| SpoolError::Read {
            path: self.dir.path.to_path_buf(),
            source: errno.into(),
        };
        let mut shots = Vec::new();
        for entry in rustix::fs::Dir::read_from(&*self.dir.fd).map_err(read)? {
            let entry = entry.map_err(read)?;
            if let Ok(name) = entry.file_name().to_str()
                && is_shot_file(name)
            {
                shots.push(name.to_owned());
            }
        }
        for name in shots {
            // A directory of a ticket's name stays: it is no file of kokeWM's.
            let _ = rustix::fs::unlinkat(&*self.dir.fd, name.as_str(), AtFlags::empty());
        }
        self.files.clear();
        Ok(())
    }

    /// Whether a file of `ticket` is counted (a new ticket of that name is drawn again).
    pub(crate) fn holds(&self, ticket: &Ticket) -> bool {
        self.files.iter().any(|f| f.ticket == *ticket)
    }

    /// Counts `ticket`'s file of `bytes`, written at `at`, until it is gone.
    pub(crate) fn written(&mut self, ticket: Ticket, bytes: u64, at: MonoTime) {
        self.files.retain(|f| f.ticket != ticket);
        self.files.push(Written { ticket, bytes, at });
    }

    /// Whether the spool takes another file while `coming` more are on their way (the shots
    /// under way, each a file to come): fewer than [`SPOOL_FILES`] files there and coming, and
    /// fewer than [`SPOOL_MAX`] bytes there (the files kokectl removed counted no more).
    pub(crate) fn admits(&mut self, coming: usize) -> Result<(), SpoolError> {
        self.forget_gone();
        let files = self.files.len().saturating_add(coming);
        let bytes = (self.files.iter()).fold(0, |sum: u64, f| sum.saturating_add(f.bytes));
        if files >= SPOOL_FILES || bytes >= SPOOL_MAX {
            return Err(SpoolError::Full { files, bytes });
        }
        Ok(())
    }

    /// Whether a shot's file may be begun now: fewer than [`SPOOL_MAX`] bytes there (its place
    /// among the [`SPOOL_FILES`] was taken at its request, as a file to come). One file is
    /// written at a time, so the spool's files pass [`SPOOL_MAX`] by one picture at most.
    pub(crate) fn has_room(&mut self) -> Result<(), SpoolError> {
        self.forget_gone();
        let bytes = (self.files.iter()).fold(0, |sum: u64, f| sum.saturating_add(f.bytes));
        if bytes >= SPOOL_MAX {
            return Err(SpoolError::Full {
                files: self.files.len(),
                bytes,
            });
        }
        Ok(())
    }

    /// Removes the files written [`FILE_LIFE`] or longer before `now`, fetched or not (and
    /// counts no more those kokectl removed).
    pub(crate) fn expire(&mut self, now: MonoTime) {
        self.forget_gone();
        let dir = &self.dir;
        self.files.retain(|f| {
            if now.saturating_duration_since(f.at) < FILE_LIFE {
                return true;
            }
            let _ = dir.remove(&f.ticket);
            false
        });
    }

    /// Counts no more the files that are gone (kokectl took them).
    fn forget_gone(&mut self) {
        let dir = &self.dir;
        self.files.retain(|f| !dir.is_gone(&f.ticket));
    }

    /// When the oldest file counted is removed.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        (self.files.iter())
            .filter_map(|f| f.at.checked_add(FILE_LIFE))
            .min()
    }
}

/// The name of `ticket`'s file.
fn file_name(ticket: &Ticket) -> String {
    format!("{ticket}{SUFFIX}")
}

/// Whether `name` is a ticket's file's.
fn is_shot_file(name: &str) -> bool {
    name.strip_suffix(SUFFIX).and_then(Ticket::parse).is_some()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{Read as _, Write as _};
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};

    use rustix::process::getuid;

    use super::*;

    fn at(secs: f64) -> MonoTime {
        MonoTime::ORIGIN
            .checked_add(Duration::from_secs_f64(secs))
            .expect("a time")
    }

    fn ticket(n: u64) -> Ticket {
        Ticket::parse(&format!("shot-{n:016x}")).expect("a ticket")
    }

    fn mode_of(path: &Path) -> u32 {
        fs::symlink_metadata(path).expect("there").mode() & 0o7777
    }

    fn chmod(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("chmod");
    }

    /// A spool in a new directory, and that directory.
    fn spool() -> (tempfile::TempDir, Spool) {
        let base = tempfile::tempdir().expect("a directory");
        let spool = Spool::open(&base.path().join("kokewm-test-shots"), getuid()).expect("opened");
        (base, spool)
    }

    /// Writes `ticket`'s file of `contents` and counts it as written at `at`.
    fn write(spool: &mut Spool, ticket: &Ticket, contents: &[u8], bytes: u64, at: MonoTime) {
        let mut file = spool.dir().create(ticket).expect("made");
        file.write_all(contents).expect("written");
        spool.written(ticket.clone(), bytes, at);
    }

    /// Plan D13: the spool is made `0700` when absent and opened again as it is; refused when
    /// it is open to its group or others, another user's, a file, or a link (to a directory
    /// of its own).
    #[test]
    fn the_spool_is_kokewms_own_directory() {
        let base = tempfile::tempdir().expect("a directory");
        let path = base.path().join("kokewm-test-shots");
        drop(Spool::open(&path, getuid()).expect("made"));
        assert!(fs::symlink_metadata(&path).expect("there").is_dir());
        assert_eq!(mode_of(&path), 0o700);
        drop(Spool::open(&path, getuid()).expect("its own, opened again"));

        let other = Uid::from_raw(getuid().as_raw().wrapping_add(1));
        assert!(
            matches!(Spool::open(&path, other), Err(SpoolError::NotOwn { .. })),
            "another user's"
        );
        chmod(&path, 0o750);
        assert!(
            matches!(Spool::open(&path, getuid()), Err(SpoolError::NotOwn { .. })),
            "open to its group"
        );
        chmod(&path, 0o701);
        assert!(
            matches!(Spool::open(&path, getuid()), Err(SpoolError::NotOwn { .. })),
            "open to others"
        );

        let file = base.path().join("file-shots");
        fs::write(&file, b"kept").expect("a file");
        assert!(
            matches!(Spool::open(&file, getuid()), Err(SpoolError::NotOwn { .. })),
            "a file"
        );
        assert_eq!(fs::read(&file).expect("there"), b"kept");

        let real = base.path().join("real");
        fs::create_dir(&real).expect("a directory");
        chmod(&real, 0o700);
        let link = base.path().join("link-shots");
        symlink(&real, &link).expect("a link");
        assert!(
            matches!(Spool::open(&link, getuid()), Err(SpoolError::NotOwn { .. })),
            "a link"
        );
    }

    /// Plan D13: a shot's file is new and `0600`, made by the writer thread through its own
    /// handle; a file or a link already at its name is refused, and the link's target is not
    /// written.
    #[test]
    fn a_shots_file_is_new_and_the_users_alone() {
        let (base, spool) = spool();
        let dir = spool.dir().clone();
        let first = ticket(1);
        let made = std::thread::spawn(move || {
            let mut file = dir.create(&first)?;
            file.write_all(b"picture")
        });
        made.join().expect("the writer").expect("made and written");
        assert_eq!(mode_of(&spool.dir().path_of(&ticket(1))), 0o600);
        assert_eq!(
            spool
                .dir()
                .create(&ticket(1))
                .map(|_| ())
                .map_err(|e| e.kind()),
            Err(io::ErrorKind::AlreadyExists)
        );
        assert_eq!(
            fs::read(spool.dir().path_of(&ticket(1))).expect("there"),
            b"picture"
        );

        let target = base.path().join("target");
        fs::write(&target, b"kept").expect("a file");
        chmod(&target, 0o644);
        symlink(&target, spool.dir().path_of(&ticket(2))).expect("a planted link");
        assert_eq!(
            spool
                .dir()
                .create(&ticket(2))
                .map(|_| ())
                .map_err(|e| e.kind()),
            Err(io::ErrorKind::AlreadyExists)
        );
        assert_eq!(fs::read(&target).expect("there"), b"kept");
        assert_eq!(mode_of(&target), 0o644);
    }

    /// Plan D13 [R20]: the spool goes through the directory it opened: moved away and a link
    /// to another directory put in its place, its files are made, seen and removed in the
    /// directory it opened, and nothing in the other.
    #[test]
    fn a_spool_replaced_by_a_symlink_after_open_is_not_written_through() {
        let (base, mut spool) = spool();
        let path = base.path().join("kokewm-test-shots");
        let moved = base.path().join("moved");
        fs::rename(&path, &moved).expect("moved");
        let elsewhere = base.path().join("elsewhere");
        fs::create_dir(&elsewhere).expect("a directory");
        chmod(&elsewhere, 0o700);
        symlink(&elsewhere, &path).expect("a link in its place");

        write(&mut spool, &ticket(1), b"picture", 7, at(1.0));
        assert!(moved.join("shot-0000000000000001.png").is_file());
        assert_eq!(fs::read_dir(&elsewhere).expect("read").count(), 0);
        assert!(spool.admits(0).is_ok());
        assert!(spool.holds(&ticket(1)), "seen where it was made");

        spool.dir().remove(&ticket(1)).expect("removed");
        assert!(!moved.join("shot-0000000000000001.png").exists());
        assert!(spool.admits(0).is_ok());
        assert!(!spool.holds(&ticket(1)), "seen gone");
    }

    /// Plan D13 [R20]: the start removes every file of a ticket's name (a partial one a crash
    /// left, a link of that name, not its target) and nothing else: no other name, upper-case
    /// or shorter digits, another suffix, a window's identifier, a directory of a ticket's
    /// name.
    #[test]
    fn the_start_leaves_files_that_are_not_shots() {
        let (base, mut spool) = spool();
        let dir = base.path().join("kokewm-test-shots");
        let outside = base.path().join("outside.png");
        fs::write(&outside, b"kept").expect("a file");
        fs::write(dir.join("shot-0123456789abcdef.png"), b"partial").expect("a file");
        symlink(&outside, dir.join("shot-ffffffffffffffff.png")).expect("a link");
        let kept = [
            "shot-0123456789ABCDEF.png",
            "shot-0123456789abcde.png",
            "shot-0123456789abcdef.png.part",
            "shot-0123456789abcdef",
            "0000002a.7.png",
            "notes.txt",
            "other.png",
        ];
        for name in kept {
            fs::write(dir.join(name), b"kept").expect("a file");
        }
        fs::create_dir(dir.join("shot-1111111111111111.png")).expect("a directory");

        spool.clear().expect("cleared");
        let mut left: Vec<String> = fs::read_dir(&dir)
            .expect("read")
            .map(|e| {
                e.expect("an entry")
                    .file_name()
                    .into_string()
                    .expect("UTF-8")
            })
            .collect();
        left.sort();
        let mut expected: Vec<String> = kept.iter().map(|n| (*n).to_owned()).collect();
        expected.push("shot-1111111111111111.png".to_owned());
        expected.sort();
        assert_eq!(left, expected);
        assert_eq!(
            fs::read(&outside).expect("there"),
            b"kept",
            "the link's target"
        );
    }

    /// Plan D13: kokeWM removes each file 30 s after it was written, not a nanosecond before;
    /// the next deadline is the oldest file's.
    #[test]
    fn files_go_30_s_after_they_were_written() {
        let (_base, mut spool) = spool();
        write(&mut spool, &ticket(1), b"first", 5, at(1.0));
        write(&mut spool, &ticket(2), b"second", 6, at(11.0));
        assert_eq!(spool.deadline(), Some(at(31.0)));
        let exists = |spool: &Spool, n| spool.dir().path_of(&ticket(n)).exists();

        let just_before = at(31.0)
            .since_origin()
            .checked_sub(Duration::from_nanos(1))
            .map(MonoTime::from_since_origin)
            .expect("a time");
        spool.expire(just_before);
        assert!(exists(&spool, 1) && exists(&spool, 2));
        spool.expire(at(31.0));
        assert!(!exists(&spool, 1), "the first goes at 30 s");
        assert!(exists(&spool, 2));
        assert!(!spool.holds(&ticket(1)));
        assert_eq!(spool.deadline(), Some(at(41.0)));
        spool.expire(at(41.0));
        assert!(!exists(&spool, 2));
        assert_eq!(spool.deadline(), None);
    }

    /// Plan D13 [R20]: a file counts while it is there, however often the spool looks and
    /// whatever its shot's state was told (the spool keeps none); once kokectl removes it, the
    /// next look counts it no more.
    #[test]
    fn a_fetched_file_counts_until_it_is_gone() {
        let (_base, mut spool) = spool();
        write(&mut spool, &ticket(1), b"picture", SPOOL_MAX, at(1.0));
        assert!(matches!(
            spool.admits(0),
            Err(SpoolError::Full {
                files: 1,
                bytes: SPOOL_MAX
            })
        ));
        spool.expire(at(2.0));
        assert!(
            matches!(spool.admits(0), Err(SpoolError::Full { .. })),
            "still there at a later look"
        );
        assert!(spool.holds(&ticket(1)));

        fs::remove_file(spool.dir().path_of(&ticket(1))).expect("kokectl takes it");
        assert!(spool.admits(0).is_ok(), "gone");
        assert!(!spool.holds(&ticket(1)));
        assert_eq!(spool.deadline(), None);
    }

    /// Judgment-log 149.11 (the streams review's m1): a shot's file is begun only while the
    /// files there hold less than 256 MiB (their count was taken at the request); a file
    /// kokectl took counts no more.
    #[test]
    fn a_file_is_begun_only_below_the_spools_bytes() {
        let (_base, mut spool) = spool();
        write(&mut spool, &ticket(1), b"picture", SPOOL_MAX - 1, at(1.0));
        assert!(spool.has_room().is_ok(), "below");
        write(&mut spool, &ticket(2), b"picture", 1, at(1.0));
        assert!(matches!(
            spool.has_room(),
            Err(SpoolError::Full {
                files: 2,
                bytes: SPOOL_MAX
            })
        ));
        fs::remove_file(spool.dir().path_of(&ticket(2))).expect("kokectl takes it");
        assert!(spool.has_room().is_ok(), "gone");
    }

    /// Plan D13 [R20]: a file left behind (its state told, never removed) goes 30 s after it
    /// was written; a reader that opened it before still reads it whole.
    #[test]
    fn a_fetched_file_left_behind_goes_30_s_after_it_was_written() {
        let (_base, mut spool) = spool();
        write(&mut spool, &ticket(1), b"picture", 7, at(0.0));
        let path = spool.dir().path_of(&ticket(1));
        let mut reader = File::open(&path).expect("kokectl opens it");
        spool.expire(at(30.0));
        assert!(!path.exists(), "removed");
        assert!(!spool.holds(&ticket(1)));
        let mut read = Vec::new();
        reader.read_to_end(&mut read).expect("read");
        assert_eq!(read, b"picture", "read whole");
    }

    /// Plan D13 [R20]: past 32 files or 256 MiB a new shot is refused, the files fetched or
    /// not (the spool keeps no such state); 31 files and a byte under 256 MiB still take one.
    #[test]
    fn past_256_mib_or_32_files_in_the_spool_a_shot_is_refused_fetched_or_not() {
        let (_base, mut spool) = spool();
        for n in 0..31 {
            write(&mut spool, &ticket(n), b"p", 1, at(1.0));
        }
        assert!(spool.admits(0).is_ok(), "31 files");
        assert!(
            matches!(spool.admits(1), Err(SpoolError::Full { files: 32, .. })),
            "31 files and a shot under way"
        );
        write(&mut spool, &ticket(31), b"p", 1, at(1.0));
        assert!(matches!(
            spool.admits(0),
            Err(SpoolError::Full {
                files: 32,
                bytes: 32
            })
        ));

        let (_base, mut spool) = super::tests::spool();
        write(&mut spool, &ticket(1), b"p", SPOOL_MAX / 2, at(1.0));
        write(&mut spool, &ticket(2), b"p", SPOOL_MAX / 2 - 1, at(1.0));
        assert!(spool.admits(0).is_ok(), "a byte under 256 MiB");
        write(&mut spool, &ticket(3), b"p", 1, at(1.0));
        assert!(matches!(
            spool.admits(0),
            Err(SpoolError::Full {
                files: 3,
                bytes: SPOOL_MAX
            })
        ));
    }
}
