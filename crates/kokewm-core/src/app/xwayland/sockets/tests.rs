// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: the X sockets in a directory of the test's own under `target/`, with abstract names
//! under it too, so that nothing reaches the desktop's X sockets or another test's.

use std::fs;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use koke_time::Clock as _;

use rustix::io::{FdFlags, fcntl_getfd};
use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType};

use super::{X11Sockets, XSocketPlace};
use crate::app::clock::MonotonicClock;
use crate::app::xwayland::XwaylandError;

static DIRS: AtomicU32 = AtomicU32::new(0);

/// A directory of the test's own, removed when dropped, and a place in it for `displays`.
struct TestPlace {
    root: PathBuf,
    place: XSocketPlace,
}

impl TestPlace {
    fn new(first: u32, last: u32) -> Self {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/xsock");
        fs::create_dir_all(&base).unwrap();
        let base = base.canonicalize().unwrap();
        let n = DIRS.fetch_add(1, Ordering::Relaxed);
        let root = base.join(format!("{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        Self {
            place: XSocketPlace {
                dir: root.clone(),
                abstract_base: root.clone(),
                displays: first..=last,
            },
            root,
        }
    }

    /// The socket directory, created as the desktop's would be.
    fn socket_dir(&self) -> PathBuf {
        let dir = self.root.join(".X11-unix");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn socket_path(&self, display: u32) -> PathBuf {
        self.place.socket_path(display)
    }

    fn lock_path(&self, display: u32) -> PathBuf {
        self.place.lock_path(display)
    }

    /// Connects to the abstract socket of `display`.
    fn connect_abstract(&self, display: u32) -> rustix::io::Result<OwnedFd> {
        let fd = socket()?;
        let name = self.place.abstract_name(display);
        let addr = SocketAddrUnix::new_abstract_name(name.as_os_str().as_encoded_bytes())?;
        rustix::net::connect(&fd, &addr)?;
        Ok(fd)
    }

    /// Binds and listens on the abstract name of `display`, as another X server would.
    fn listen_abstract(&self, display: u32) -> OwnedFd {
        let fd = socket().unwrap();
        let name = self.place.abstract_name(display);
        let addr = SocketAddrUnix::new_abstract_name(name.as_os_str().as_encoded_bytes()).unwrap();
        rustix::net::bind(&fd, &addr).unwrap();
        rustix::net::listen(&fd, 1).unwrap();
        fd
    }
}

impl Drop for TestPlace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn socket() -> rustix::io::Result<OwnedFd> {
    rustix::net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC,
        None,
    )
}

fn inode(path: &Path) -> u64 {
    fs::symlink_metadata(path).unwrap().ino()
}

/// A pid no process has: a child that has exited and been reaped.
fn dead_pid() -> u32 {
    let mut child = Command::new("true").spawn().unwrap();
    child.wait().unwrap();
    child.id()
}

fn lock_text(pid: u32) -> String {
    format!("{pid:>10}\n")
}

/// The first free number gets a lock file with kokeWM's pid, and both sockets listen,
/// close-on-exec and non-blocking; dropping them removes the files.
#[test]
fn takes_the_first_display_with_a_lock_and_both_sockets() {
    let t = TestPlace::new(90, 92);

    let sockets = X11Sockets::open(&t.place).expect("a free display");

    assert_eq!(sockets.display(), 90);
    assert_eq!(
        fs::read_to_string(t.lock_path(90)).unwrap(),
        lock_text(std::process::id())
    );
    UnixStream::connect(t.socket_path(90)).expect("the socket file listens");
    t.connect_abstract(90).expect("the abstract socket listens");
    for listener in sockets.listeners() {
        assert!(fcntl_getfd(listener).unwrap().contains(FdFlags::CLOEXEC));
        let status = rustix::fs::fcntl_getfl(listener).unwrap();
        assert!(status.contains(rustix::fs::OFlags::NONBLOCK));
        let accepted = rustix::net::accept_with(listener.as_fd(), SocketFlags::CLOEXEC);
        assert!(accepted.is_ok(), "a connection waits: {accepted:?}");
    }

    drop(sockets);
    assert!(!t.lock_path(90).exists());
    assert!(!t.socket_path(90).exists());
}

/// A live X server that holds no lock (its socket file listens) is skipped, and neither its
/// socket file nor a lock is touched.
#[test]
fn skips_a_live_listener_without_a_lock_and_leaves_it_alone() {
    let t = TestPlace::new(90, 91);
    t.socket_dir();
    let theirs = UnixListener::bind(t.socket_path(90)).unwrap();
    let their_inode = inode(&t.socket_path(90));

    let sockets = X11Sockets::open(&t.place).expect("a free display");

    assert_eq!(sockets.display(), 91);
    assert!(!t.lock_path(90).exists(), "a lock was left for display 90");
    assert_eq!(inode(&t.socket_path(90)), their_inode);
    let _client = UnixStream::connect(t.socket_path(90)).expect("theirs still listens");
    theirs.accept().expect("theirs gets the connection");
    drop(sockets);
    assert_eq!(inode(&t.socket_path(90)), their_inode, "drop left theirs");
}

/// A number whose abstract name is taken is skipped before anything is created for it.
#[test]
fn skips_a_display_whose_abstract_name_is_taken() {
    let t = TestPlace::new(90, 91);
    let _theirs = t.listen_abstract(90);

    let sockets = X11Sockets::open(&t.place).expect("a free display");

    assert_eq!(sockets.display(), 91);
    assert!(!t.lock_path(90).exists());
    assert!(!t.socket_path(90).exists());
}

/// A lock file whose process lives is left as it is, and its number skipped.
#[test]
fn skips_a_display_locked_by_a_live_process() {
    let t = TestPlace::new(90, 91);
    let theirs = lock_text(std::process::id());
    fs::write(t.lock_path(90), &theirs).unwrap();

    let sockets = X11Sockets::open(&t.place).expect("a free display");

    assert_eq!(sockets.display(), 91);
    assert_eq!(fs::read_to_string(t.lock_path(90)).unwrap(), theirs);
    assert!(!t.socket_path(90).exists());
}

/// A lock file whose process is gone, and a socket file nothing listens on, are what a
/// crashed X server left: both are taken over.
#[test]
fn takes_over_what_a_dead_server_left() {
    let t = TestPlace::new(90, 91);
    fs::write(t.lock_path(90), lock_text(dead_pid())).unwrap();
    t.socket_dir();
    drop(UnixListener::bind(t.socket_path(90)).unwrap());
    assert!(
        t.socket_path(90).exists(),
        "the premise: a socket file is left"
    );

    let sockets = X11Sockets::open(&t.place).expect("a free display");

    assert_eq!(sockets.display(), 90);
    assert_eq!(
        fs::read_to_string(t.lock_path(90)).unwrap(),
        lock_text(std::process::id())
    );
    UnixStream::connect(t.socket_path(90)).expect("the new socket file listens");
}

/// B5-10: the stale lock file it read, not the file at its path when it removes it: a lock
/// another X server put in its place in between stays, and the number is skipped. The lock
/// it reads is a FIFO, so that the test replaces it while kokeWM waits to read it.
#[test]
fn leaves_a_lock_put_in_place_of_the_stale_one_it_read() {
    let t = TestPlace::new(90, 91);
    let lock = t.lock_path(90);
    let mode = rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR;
    rustix::fs::mknodat(rustix::fs::CWD, &lock, rustix::fs::FileType::Fifo, mode, 0).unwrap();
    let theirs = t.root.join("theirs");
    fs::write(&theirs, "someone else's").unwrap();
    let their_inode = inode(&theirs);
    let dead = dead_pid();
    let writer = {
        let lock = lock.clone();
        std::thread::spawn(move || {
            // Opens once kokeWM opened it to read (ENXIO before), then puts theirs in its
            // place before kokeWM reads what it holds: a dead pid.
            let flags = rustix::fs::OFlags::WRONLY
                | rustix::fs::OFlags::NONBLOCK
                | rustix::fs::OFlags::CLOEXEC;
            let start = MonotonicClock.now();
            let fifo = loop {
                let waited = MonotonicClock.now().saturating_duration_since(start);
                match rustix::fs::open(&lock, flags, rustix::fs::Mode::empty()) {
                    Ok(fifo) => break fifo,
                    Err(rustix::io::Errno::NXIO) if waited < Duration::from_secs(10) => {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    Err(e) => panic!("kokeWM did not read the lock: {e}"),
                }
            };
            fs::rename(&theirs, &lock).unwrap();
            rustix::io::write(&fifo, lock_text(dead).as_bytes()).unwrap();
        })
    };

    let sockets = X11Sockets::open(&t.place).expect("a free display");
    writer.join().unwrap();

    assert_eq!(sockets.display(), 91);
    assert_eq!(fs::read_to_string(&lock).unwrap(), "someone else's");
    assert_eq!(inode(&lock), their_inode);
    assert!(!t.socket_path(90).exists());
}

/// A file at the socket path that is not a socket is not removed.
#[test]
fn leaves_a_file_that_is_no_socket() {
    let t = TestPlace::new(90, 91);
    t.socket_dir();
    fs::write(t.socket_path(90), "not a socket").unwrap();

    let sockets = X11Sockets::open(&t.place).expect("a free display");

    assert_eq!(sockets.display(), 91);
    assert_eq!(
        fs::read_to_string(t.socket_path(90)).unwrap(),
        "not a socket"
    );
    assert!(!t.lock_path(90).exists());
}

/// A filesystem can recycle an unlinked lock's inode as soon as its last fd is closed.
#[test]
fn locks_keep_their_inode_until_cleanup() {
    let t = TestPlace::new(90, 90);
    let path = t.lock_path(90);
    for stale in [false, true] {
        let lock = if stale {
            fs::write(&path, lock_text(dead_pid())).unwrap();
            super::stale_lock(&path).unwrap()
        } else {
            super::create_lock(&path).unwrap()
        };
        let original = fs::metadata(&path).unwrap();
        fs::remove_file(&path).unwrap();
        let pinned = fs::read_dir("/proc/self/fd").unwrap().flatten().any(|fd| {
            fs::metadata(fd.path()).is_ok_and(|m| {
                m.dev() == original.dev() && m.ino() == original.ino() && m.nlink() == 0
            })
        });
        assert!(pinned, "lock inode released before cleanup (stale={stale})");
        drop(lock);
    }
}

/// Drop removes only the files it created: a lock file or socket file put in their place
/// since stays.
#[test]
fn drop_leaves_files_that_replaced_its_own() {
    let t = TestPlace::new(90, 90);
    let sockets = X11Sockets::open(&t.place).expect("a free display");
    fs::remove_file(t.lock_path(90)).unwrap();
    fs::write(t.lock_path(90), "someone else's").unwrap();
    fs::remove_file(t.socket_path(90)).unwrap();
    let _theirs = UnixListener::bind(t.socket_path(90)).unwrap();
    let their_inode = inode(&t.socket_path(90));

    drop(sockets);

    assert_eq!(
        fs::read_to_string(t.lock_path(90)).unwrap(),
        "someone else's"
    );
    assert_eq!(inode(&t.socket_path(90)), their_inode);
}

/// Without a free number in the range there is no display.
#[test]
fn no_free_display_is_an_error() {
    let t = TestPlace::new(90, 90);
    let _theirs = t.listen_abstract(90);

    let opened = X11Sockets::open(&t.place);

    assert!(
        matches!(
            opened,
            Err(XwaylandError::NoFreeDisplay {
                first: 90,
                last: 90
            })
        ),
        "{opened:?}"
    );
}

/// A missing socket directory is created as X's: sticky and open to every user.
#[test]
fn creates_the_socket_directory_as_x_does() {
    let t = TestPlace::new(90, 90);

    let _sockets = X11Sockets::open(&t.place).expect("a free display");

    let mode = fs::metadata(t.root.join(".X11-unix"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o7777, 0o1777);
}
