// SPDX-License-Identifier: GPL-3.0-or-later
//! Notices changes of `config.toml`: inotify on its directory, on the directory's name in
//! its parent, and on the directory of the file's target when it is a symlink (to the end
//! of its chain of links, even when that names nothing yet). Each change follows them again:
//! the directory renamed, removed or made again, a link to the directory pointed elsewhere,
//! the file's link pointed elsewhere. So editors' saves by rename, dotfile links and their
//! replacement, and dotfile managers' switches of the whole directory are all seen, until
//! the parent itself goes. `Debounce` turns a burst of changes into one reload once the
//! file has been quiet for a while.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use koke_time::MonoTime;
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use rustix::io::Errno;

/// What happens in a watched directory that may change the file: it is written, created,
/// renamed or removed, or the directory itself goes.
const EVENTS: WatchFlags = WatchFlags::CREATE
    .union(WatchFlags::MODIFY)
    .union(WatchFlags::CLOSE_WRITE)
    .union(WatchFlags::MOVED_FROM)
    .union(WatchFlags::MOVED_TO)
    .union(WatchFlags::DELETE)
    .union(WatchFlags::DELETE_SELF)
    .union(WatchFlags::MOVE_SELF)
    .union(WatchFlags::ONLYDIR);

/// The events of one read.
const READ_BUFFER: usize = 4096;
/// The most links a chain of symlinks is followed through (Linux's MAXSYMLINKS).
const LINK_LIMIT: usize = 40;

/// A watched name: a watch descriptor (a directory) and a file name in it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Watched {
    wd: i32,
    name: OsString,
}

/// Watches one file of a directory; see the module documentation.
#[derive(Debug)]
pub(crate) struct ConfigWatcher {
    inotify: OwnedFd,
    /// The directory, as given.
    dir: PathBuf,
    /// The file's name in it.
    name: OsString,
    /// The file, as given.
    file: PathBuf,
    /// The directory's name in the directory that holds it, if that can be watched.
    place: Option<Watched>,
    /// The file in its directory, while there is a directory at its path.
    link: Option<Watched>,
    /// The file's target in its directory, while the file is a symlink whose target's
    /// directory is there.
    target: Option<Watched>,
}

impl ConfigWatcher {
    /// Watches `name` in `dir`, which must exist.
    pub(crate) fn new(dir: &Path, name: &str) -> io::Result<Self> {
        let inotify = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?;
        let wd = inotify::add_watch(&inotify, dir, EVENTS)?;
        let place = watch_place(&inotify, dir);
        let mut watcher = Self {
            inotify,
            dir: dir.to_owned(),
            name: name.into(),
            file: dir.join(name),
            place,
            link: Some(Watched {
                wd,
                name: name.into(),
            }),
            target: None,
        };
        watcher.target = watcher.watch_target();
        Ok(watcher)
    }

    /// Reads what happened since the last call: whether the file may have changed.
    pub(crate) fn changed(&mut self) -> io::Result<bool> {
        let mut buffer = [MaybeUninit::uninit(); READ_BUFFER];
        let mut events = inotify::Reader::new(&self.inotify, &mut buffer);
        let mut changed = false;
        loop {
            match events.next() {
                Ok(event) => changed |= self.concerns(&event),
                Err(Errno::AGAIN) => break,
                Err(e) => return Err(e.into()),
            }
        }
        if changed {
            self.follow();
        }
        Ok(changed)
    }

    /// What is watched: the directory's name in its place, the file, the file's target.
    fn watched(&self) -> impl Iterator<Item = &Watched> {
        self.place.iter().chain(&self.link).chain(&self.target)
    }

    /// Whether `event` may change the file: it names the file, its target or its directory,
    /// a watched directory went, or events were lost.
    fn concerns(&self, event: &inotify::Event<'_>) -> bool {
        if event.events().contains(ReadFlags::QUEUE_OVERFLOW) {
            return true;
        }
        match event.file_name() {
            Some(name) => self
                .watched()
                .any(|w| w.wd == event.wd() && w.name.as_bytes() == name.to_bytes()),
            None => {
                event
                    .events()
                    .intersects(ReadFlags::DELETE_SELF | ReadFlags::MOVE_SELF)
                    && self.watched().any(|w| w.wd == event.wd())
            }
        }
    }

    /// Watches the directory now at the directory's path and the file's target now, then
    /// lets go of the watches of those before that nothing holds any more (the directory
    /// renamed away, the link's old target). A directory watched again keeps its watch: the
    /// same inode gets the same descriptor.
    fn follow(&mut self) {
        let before: Vec<i32> = self.link.iter().chain(&self.target).map(|w| w.wd).collect();
        self.link = self.watch_dir();
        self.target = self.watch_target();
        for wd in before {
            if !self.watched().any(|w| w.wd == wd) {
                // The kernel removed it already if its directory went.
                let _ = inotify::remove_watch(&self.inotify, wd);
            }
        }
    }

    /// The file in the directory at the directory's path, watched, if there is one.
    fn watch_dir(&self) -> Option<Watched> {
        match inotify::add_watch(&self.inotify, &self.dir, EVENTS) {
            Ok(wd) => Some(Watched {
                wd,
                name: self.name.clone(),
            }),
            Err(Errno::NOENT) => None,
            Err(e) => {
                tracing::warn!(
                    dir = %self.dir.display(),
                    %e,
                    "cannot watch the configuration directory"
                );
                None
            }
        }
    }

    /// The file's target in its directory, watched, while the file is a symlink whose
    /// target's directory is there.
    fn watch_target(&self) -> Option<Watched> {
        let target = link_target(&self.file)?;
        let (dir, name) = place_of(&target)?;
        match inotify::add_watch(&self.inotify, dir, EVENTS) {
            Ok(wd) => Some(Watched {
                wd,
                name: name.to_owned(),
            }),
            Err(e) => {
                tracing::warn!(
                    dir = %dir.display(),
                    %e,
                    "cannot watch the configuration's link target"
                );
                None
            }
        }
    }
}

/// Watches the name of `dir` in the directory that holds it, so that a directory made at its
/// path is seen.
fn watch_place(inotify: &OwnedFd, dir: &Path) -> Option<Watched> {
    let Some((holder, name)) = place_of(dir) else {
        tracing::warn!(
            dir = %dir.display(),
            "the configuration directory has no name; one made again is not seen"
        );
        return None;
    };
    match inotify::add_watch(inotify, holder, EVENTS) {
        Ok(wd) => Some(Watched {
            wd,
            name: name.to_owned(),
        }),
        Err(e) => {
            tracing::warn!(
                dir = %holder.display(),
                %e,
                "cannot watch the configuration directory's parent; one made again is not seen"
            );
            None
        }
    }
}

/// Where `path` is: the directory that holds it (`.` for a bare name) and its name there.
/// `None` for a path that ends in no name (`/`, `..`).
fn place_of(path: &Path) -> Option<(&Path, &OsStr)> {
    let name = path.file_name()?;
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Some((dir, name))
}

/// Where the symlink `file` leads, through its chain of links: the last name, which may name
/// nothing yet (a dotfile link before its checkout). `None` when `file` is no symlink, or
/// the chain cannot be followed (a loop, a component that is no directory).
fn link_target(file: &Path) -> Option<PathBuf> {
    let mut path = file.to_owned();
    for hop in 0..LINK_LIMIT {
        match fs::read_link(&path) {
            // A relative target is resolved from the link's directory, as the kernel does.
            Ok(target) => path = path.parent().unwrap_or(Path::new("")).join(target),
            Err(e)
                if hop > 0
                    && matches!(
                        e.kind(),
                        io::ErrorKind::InvalidInput | io::ErrorKind::NotFound
                    ) =>
            {
                return Some(path);
            }
            Err(_) => return None,
        }
    }
    None
}

impl AsFd for ConfigWatcher {
    /// Readable when something happened.
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.inotify.as_fd()
    }
}

/// Waits for a quiet time after the last of a burst of changes.
#[derive(Clone, Debug)]
pub(crate) struct Debounce {
    quiet: Duration,
    due: Option<MonoTime>,
}

impl Debounce {
    /// Debounces with `quiet` time.
    pub(crate) fn new(quiet: Duration) -> Self {
        Self { quiet, due: None }
    }

    /// A change at `now`: the time is due once `quiet` passes without another. Returns
    /// when.
    pub(crate) fn changed(&mut self, now: MonoTime) -> MonoTime {
        let due = now.checked_add(self.quiet).unwrap_or(now);
        self.due = Some(due);
        due
    }

    /// When the time is due, if a change waits.
    #[cfg(test)]
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.due
    }

    /// Whether the quiet time after the last change has passed at `now`: true once per
    /// burst.
    pub(crate) fn due(&mut self, now: MonoTime) -> bool {
        let due = self.due.is_some_and(|due| due <= now);
        if due {
            self.due = None;
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::Path;
    use std::time::Duration;

    use koke_time::{Clock, ManualClock, MonoTime};

    use super::{ConfigWatcher, Debounce};

    const QUIET: Duration = Duration::from_millis(50);

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_change_is_due_once_after_the_quiet_time() {
        let clock = ManualClock::new(MonoTime::from_since_origin(Duration::from_secs(1)));
        let mut d = Debounce::new(QUIET);
        assert_eq!(d.deadline(), None);
        assert!(!d.due(clock.now()), "no change, never due");

        let at = d.changed(clock.now());
        assert_eq!(at, clock.now().checked_add(QUIET).expect("no overflow"));
        assert_eq!(d.deadline(), Some(at));
        clock.advance(ms(49));
        assert!(!d.due(clock.now()));
        clock.advance(ms(1));
        assert!(d.due(clock.now()), "due at the deadline");
        assert_eq!(d.deadline(), None);
        assert!(!d.due(clock.now()), "once");
        clock.advance(ms(500));
        assert!(!d.due(clock.now()));
    }

    #[test]
    fn each_change_of_a_burst_restarts_the_quiet_time() {
        let clock = ManualClock::new(MonoTime::from_since_origin(Duration::from_secs(1)));
        let mut d = Debounce::new(QUIET);
        let start = clock.now();
        for _ in 0..10 {
            d.changed(clock.now());
            clock.advance(ms(30));
            assert!(!d.due(clock.now()), "the burst goes on");
        }
        let last = start.checked_add(ms(270)).expect("no overflow");
        assert_eq!(d.deadline(), last.checked_add(QUIET));
        clock.set(last.checked_add(QUIET).expect("no overflow"));
        assert!(d.due(clock.now()));
        assert!(!d.due(clock.now()));
    }

    #[test]
    fn a_late_check_is_due_once() {
        let clock = ManualClock::new(MonoTime::from_since_origin(Duration::from_secs(1)));
        let mut d = Debounce::new(QUIET);
        d.changed(clock.now());
        clock.advance(Duration::from_secs(10));
        assert!(d.due(clock.now()));
        assert!(!d.due(clock.now()));
    }

    fn watcher(dir: &Path) -> ConfigWatcher {
        let mut w = ConfigWatcher::new(dir, "config.toml").expect("a watcher");
        assert!(!w.changed().expect("read"), "nothing happened yet");
        w
    }

    /// Writes `text` to `file` as editors save: a new file renamed over the old one.
    fn save_by_rename(file: &Path, text: &str) {
        let temp = file.with_extension("toml.tmp");
        fs::write(&temp, text).expect("written");
        fs::rename(&temp, file).expect("renamed");
    }

    #[test]
    fn writes_renames_and_removals_of_the_file_are_changes() {
        let dir = tempfile::tempdir().expect("a directory");
        let file = dir.path().join("config.toml");
        fs::write(&file, "").expect("written");
        let mut w = watcher(dir.path());

        fs::write(&file, "[cursor]\n").expect("written");
        assert!(w.changed().expect("read"));
        assert!(!w.changed().expect("read"), "read once");

        save_by_rename(&file, "[power]\n");
        assert!(w.changed().expect("read"));

        fs::remove_file(&file).expect("removed");
        assert!(w.changed().expect("read"));

        fs::write(&file, "").expect("written");
        assert!(w.changed().expect("read"), "created again");
    }

    #[test]
    fn other_files_of_the_directory_are_not_changes() {
        let dir = tempfile::tempdir().expect("a directory");
        let mut w = watcher(dir.path());
        fs::write(dir.path().join("outputs.toml"), "").expect("written");
        save_by_rename(&dir.path().join("notes.toml"), "x");
        fs::create_dir(dir.path().join("sub")).expect("a directory");
        assert!(!w.changed().expect("read"));
    }

    #[test]
    fn a_linked_file_is_followed_to_its_target() {
        let root = tempfile::tempdir().expect("a directory");
        let (config, dotfiles) = (root.path().join("config"), root.path().join("dotfiles"));
        fs::create_dir(&config).expect("a directory");
        fs::create_dir(&dotfiles).expect("a directory");
        let target = dotfiles.join("kokewm.toml");
        fs::write(&target, "").expect("written");
        symlink(&target, config.join("config.toml")).expect("a link");
        let mut w = watcher(&config);

        fs::write(&target, "[cursor]\n").expect("written");
        assert!(w.changed().expect("read"), "a write of the target");
        save_by_rename(&target, "[power]\n");
        assert!(w.changed().expect("read"), "a save of the target by rename");
        fs::write(dotfiles.join("other.toml"), "").expect("written");
        assert!(
            !w.changed().expect("read"),
            "another file beside the target"
        );
    }

    #[test]
    fn a_link_pointed_elsewhere_is_followed_there() {
        let root = tempfile::tempdir().expect("a directory");
        let config = root.path().join("config");
        let (old_dir, new_dir) = (root.path().join("old"), root.path().join("new"));
        for dir in [&config, &old_dir, &new_dir] {
            fs::create_dir(dir).expect("a directory");
        }
        let (old, new) = (old_dir.join("a.toml"), new_dir.join("b.toml"));
        fs::write(&old, "").expect("written");
        fs::write(&new, "").expect("written");
        let link = config.join("config.toml");
        symlink(&old, &link).expect("a link");
        let mut w = watcher(&config);

        // As `ln -sfn` does: a new link renamed over the old one.
        let temp = config.join("config.toml.new");
        symlink(&new, &temp).expect("a link");
        fs::rename(&temp, &link).expect("renamed");
        assert!(w.changed().expect("read"), "the link changed");

        fs::write(&new, "[cursor]\n").expect("written");
        assert!(w.changed().expect("read"), "the new target");
        fs::write(&old, "[cursor]\n").expect("written");
        assert!(!w.changed().expect("read"), "the old target is not watched");

        // A link to a file beside it.
        let beside = config.join("real.toml");
        fs::write(&beside, "").expect("written");
        fs::remove_file(&link).expect("removed");
        symlink("real.toml", &link).expect("a link");
        assert!(w.changed().expect("read"));
        fs::write(&beside, "[power]\n").expect("written");
        assert!(w.changed().expect("read"), "the target beside the link");
        fs::write(&new, "").expect("written");
        assert!(!w.changed().expect("read"), "the target before");
    }

    #[test]
    fn a_linked_directory_is_watched_where_it_points() {
        let root = tempfile::tempdir().expect("a directory");
        let real = root.path().join("real");
        fs::create_dir(&real).expect("a directory");
        let linked = root.path().join("linked");
        symlink(&real, &linked).expect("a link");
        let mut w = watcher(&linked);
        fs::write(real.join("config.toml"), "").expect("written");
        assert!(w.changed().expect("read"));
    }

    /// B5-09: the directory renamed away and made again at its path is watched there, and
    /// the old one no longer.
    #[test]
    fn a_directory_made_again_in_its_place_is_watched() {
        let root = tempfile::tempdir().expect("a directory");
        let config = root.path().join("config");
        fs::create_dir(&config).expect("a directory");
        fs::write(config.join("config.toml"), "").expect("written");
        let mut w = watcher(&config);

        let old = root.path().join("config.old");
        fs::rename(&config, &old).expect("renamed");
        assert!(w.changed().expect("read"), "the directory went");
        fs::create_dir(&config).expect("a directory");
        assert!(w.changed().expect("read"), "the directory was made again");
        fs::write(config.join("config.toml"), "[cursor]\n").expect("written");
        assert!(w.changed().expect("read"), "the file in the new directory");
        fs::write(old.join("config.toml"), "[power]\n").expect("written");
        assert!(
            !w.changed().expect("read"),
            "the old directory is not watched"
        );
    }

    /// B5-09: a removed directory made again is watched again.
    #[test]
    fn a_removed_directory_made_again_is_watched() {
        let root = tempfile::tempdir().expect("a directory");
        let config = root.path().join("config");
        fs::create_dir(&config).expect("a directory");
        fs::write(config.join("config.toml"), "").expect("written");
        let mut w = watcher(&config);

        fs::remove_dir_all(&config).expect("removed");
        assert!(w.changed().expect("read"), "the directory went");
        fs::create_dir(&config).expect("a directory");
        assert!(w.changed().expect("read"), "the directory was made again");
        save_by_rename(&config.join("config.toml"), "[cursor]\n");
        assert!(w.changed().expect("read"), "the file in the new directory");
    }

    /// B5-09: a linked directory pointed elsewhere (`ln -sfn`, as dotfile managers switch
    /// one) is watched where it points now, and no longer where it pointed.
    #[test]
    fn a_linked_directory_pointed_elsewhere_is_followed_there() {
        let root = tempfile::tempdir().expect("a directory");
        let (real_a, real_b) = (root.path().join("real_a"), root.path().join("real_b"));
        fs::create_dir(&real_a).expect("a directory");
        fs::create_dir(&real_b).expect("a directory");
        let linked = root.path().join("linked");
        symlink(&real_a, &linked).expect("a link");
        let mut w = watcher(&linked);

        let temp = root.path().join("linked.new");
        symlink(&real_b, &temp).expect("a link");
        fs::rename(&temp, &linked).expect("renamed");
        assert!(w.changed().expect("read"), "the link changed");
        fs::write(real_b.join("config.toml"), "").expect("written");
        assert!(w.changed().expect("read"), "the file where it points now");
        fs::write(real_a.join("config.toml"), "").expect("written");
        assert!(
            !w.changed().expect("read"),
            "the directory it pointed at is not watched"
        );
    }

    /// What happens beside the directory, in the directory that holds it, is no change.
    #[test]
    fn files_beside_the_directory_are_not_changes() {
        let root = tempfile::tempdir().expect("a directory");
        let config = root.path().join("config");
        fs::create_dir(&config).expect("a directory");
        let mut w = watcher(&config);

        fs::write(root.path().join("other.toml"), "").expect("written");
        fs::create_dir(root.path().join("sub")).expect("a directory");
        save_by_rename(&root.path().join("notes.toml"), "x");
        fs::remove_file(root.path().join("notes.toml")).expect("removed");
        assert!(!w.changed().expect("read"));
    }

    /// A file linked to a target not made yet (a dotfile link before its checkout) is
    /// watched where the link points: the target's making is a change.
    #[test]
    fn a_link_to_a_file_not_made_yet_is_watched_where_it_points() {
        let root = tempfile::tempdir().expect("a directory");
        let (config, dotfiles) = (root.path().join("config"), root.path().join("dotfiles"));
        fs::create_dir(&config).expect("a directory");
        fs::create_dir(&dotfiles).expect("a directory");
        symlink("../dotfiles/kokewm.toml", config.join("config.toml")).expect("a link");
        let mut w = watcher(&config);

        let target = dotfiles.join("kokewm.toml");
        save_by_rename(&target, "[cursor]\n");
        assert!(w.changed().expect("read"), "the target was made");
        fs::write(dotfiles.join("other.toml"), "").expect("written");
        assert!(
            !w.changed().expect("read"),
            "another file beside the target"
        );
        fs::write(&target, "[power]\n").expect("written");
        assert!(w.changed().expect("read"), "a write of the target");
    }

    #[test]
    fn a_missing_directory_cannot_be_watched() {
        let root = tempfile::tempdir().expect("a directory");
        assert!(ConfigWatcher::new(&root.path().join("absent"), "config.toml").is_err());
    }
}
