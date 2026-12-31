// SPDX-License-Identifier: GPL-3.0-or-later
//! The clients' dmabufs that are alive, and those that outlive their wl_buffer (Note 5 of the
//! M6 notes): the census lines `app.dmabuf_buffers` and `app.dmabuf_destroyed_alive`.
//!
//! A dmabuf's fds keep its memory alive, and its wl_buffer holds it: once the client destroys
//! the wl_buffer, only kokeWM can still hold it (a frame in flight, a surface that still shows
//! it, a snapshot being copied), and only briefly. So a destroyed buffer still alive a while
//! later is held by kokeWM: a few that stay are surfaces still showing a buffer their client
//! destroyed; a count that grows is a kokeWM bug. Holds no dmabuf itself.
//!
//! Each buffer is its client's: the clients that hold the most live ones, with the plane fds
//! kokeWM keeps for them, are what the fd pressure names (`app::fd_pressure`; judgment-log
//! 135).
//!
//! A live buffer is also counted by where it stands with its releases, as of the last sweep
//! ([`ReleaseState`]: `app.dmabuf_never_attached`, `app.dmabuf_attached_unreleased`,
//! `app.dmabuf_released_idle`, each with the bytes of the buffer's plane files): released
//! buffers that pile up are their client's (released after their most recent attach; another
//! surface may still show one), unreleased ones kokeWM's (judgment-log 135, F3).
//! A client's live buffers are capped by count and by the bytes of their distinct plane files
//! ([`DmabufCaps`], F8). A new buffer's plane files are read once, at its admission, and a
//! file its client's live buffers are on already counts at the size it was held at, never
//! at a later one (a memfd can grow); one buffer counts at most a cap's bytes (G1c-sync-1).

use std::collections::HashMap;
use std::collections::hash_map::Entry as MapEntry;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::time::Duration;

use koke_resource::census::{Census, CensusKey, Tracked};
use koke_time::MonoTime;
use smithay::backend::allocator::dmabuf::{Dmabuf, WeakDmabuf};
use smithay::reexports::wayland_server::backend::ClientId;

use crate::app::census_keys::{
    DMABUF_ATTACHED_UNRELEASED, DMABUF_BUFFERS, DMABUF_DESTROYED_ALIVE, DMABUF_NEVER_ATTACHED,
    DMABUF_RELEASED_IDLE,
};

/// How long a destroyed wl_buffer's dmabuf may stay alive before it is counted as held.
pub(crate) const DESTROYED_ALIVE_AFTER: Duration = Duration::from_secs(2);
/// How many of a client's live buffers the freed sample looks at.
const FREED_SAMPLE: usize = 64;

/// Where a live buffer stands with its releases (`wl_buffer.release`, counted by Smithay:
/// `Dmabuf::releases`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReleaseState {
    /// No commit has attached it.
    NeverAttached,
    /// Not released since its last commit: shown, queued, or never let go of.
    AttachedUnreleased,
    /// A wl_buffer.release was observed after its most recent attach (another surface may
    /// still show it): mostly its client keeps it.
    ReleasedIdle,
}

impl ReleaseState {
    fn key(self) -> CensusKey {
        match self {
            Self::NeverAttached => DMABUF_NEVER_ATTACHED,
            Self::AttachedUnreleased => DMABUF_ATTACHED_UNRELEASED,
            Self::ReleasedIdle => DMABUF_RELEASED_IDLE,
        }
    }

    /// The state of a buffer released `releases` times so far, and `at_commit` times at its
    /// last commit (`None`: never committed).
    fn of(at_commit: Option<u64>, releases: u64) -> Self {
        match at_commit {
            None => Self::NeverAttached,
            Some(at) if releases > at => Self::ReleasedIdle,
            Some(_) => Self::AttachedUnreleased,
        }
    }
}

/// A plane's file: its device and inode.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct FileId {
    dev: u64,
    ino: u64,
}

/// One of a buffer's distinct plane files.
#[derive(Copy, Clone, Debug)]
struct PlaneFile {
    id: FileId,
    /// Its size (`st_size`: a dma-buf's buffer size).
    bytes: u64,
    /// The buffer's planes on it, each an fd of kokeWM's.
    fds: u64,
}

/// The distinct plane files of `d`; a plane whose fd cannot be `fstat`ed has none.
fn plane_files(d: &Dmabuf) -> Vec<PlaneFile> {
    let mut files: Vec<PlaneFile> = Vec::new();
    for handle in d.handles() {
        let Ok(stat) = rustix::fs::fstat(handle) else {
            continue;
        };
        let id = FileId {
            dev: stat.st_dev,
            ino: stat.st_ino,
        };
        match files.iter_mut().find(|f| f.id == id) {
            Some(file) => file.fds += 1,
            None => files.push(PlaneFile {
                id,
                bytes: u64::try_from(stat.st_size).unwrap_or(0),
                fds: 1,
            }),
        }
    }
    files
}

/// A new buffer's distinct plane files as its admission counted them
/// ([`DmabufBuffers::admit`]), which [`DmabufBuffers::created`] counts it by.
#[derive(Debug)]
pub(crate) struct AdmittedPlanes(Vec<PlaneFile>);

/// The references to the file of `fd` (the `count:` of its fdinfo: every process's fds on it
/// and what the kernel holds, such as a GPU import); `None` without one (a memfd's fdinfo has
/// no count) or when it cannot be read.
fn fdinfo_count(fd: BorrowedFd<'_>) -> Option<u64> {
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", fd.as_raw_fd())).ok()?;
    info.lines()
        .find_map(|line| line.strip_prefix("count:"))
        .and_then(|count| count.trim().parse().ok())
}

#[derive(Debug)]
struct Entry {
    /// The client whose buffer it is, if it was known at its creation.
    client: Option<ClientId>,
    /// Its planes, each an fd kokeWM keeps while the dmabuf lives.
    planes: u64,
    files: Vec<PlaneFile>,
    /// Its releases at its last commit; `None` if no commit attached it.
    committed: Option<u64>,
    /// As of the last sweep.
    state: ReleaseState,
    /// When its wl_buffer was destroyed.
    destroyed: Option<MonoTime>,
    /// Its census line: a live buffer's, then a held destroyed one's.
    tracked: Option<Tracked>,
    /// A live buffer's release state's census line, with the bytes of its plane files.
    split: Option<Tracked>,
}

/// One client's live buffers: on which plane files, and the bytes of those.
#[derive(Debug, Default)]
struct ClientBuffers {
    live: u64,
    /// Each plane file's size and how many of the live buffers are on it.
    files: HashMap<FileId, (u64, u64)>,
    bytes: u64,
}

impl ClientBuffers {
    /// Sets each of `files` the client's live buffers are on already to the size it was
    /// held at.
    fn at_held_sizes(&self, files: &mut [PlaneFile]) {
        for file in files {
            if let Some(&(bytes, _)) = self.files.get(&file.id) {
                file.bytes = bytes;
            }
        }
    }

    /// The bytes of the files in `files` the client's live buffers are not on yet.
    fn new_bytes(&self, files: &[PlaneFile]) -> u64 {
        files
            .iter()
            .filter(|f| !self.files.contains_key(&f.id))
            .fold(0, |sum, f| sum.saturating_add(f.bytes))
    }

    fn add(&mut self, files: &[PlaneFile]) {
        self.live += 1;
        for file in files {
            match self.files.entry(file.id) {
                MapEntry::Occupied(mut on) => on.get_mut().1 += 1,
                MapEntry::Vacant(new) => {
                    new.insert((file.bytes, 1));
                    self.bytes = self.bytes.saturating_add(file.bytes);
                }
            }
        }
    }

    fn remove(&mut self, files: &[PlaneFile]) {
        self.live = self.live.saturating_sub(1);
        for file in files {
            if let MapEntry::Occupied(mut on) = self.files.entry(file.id) {
                on.get_mut().1 -= 1;
                if on.get().1 == 0 {
                    let (bytes, _) = on.remove();
                    self.bytes = self.bytes.saturating_sub(bytes);
                }
            }
        }
    }

    /// The most of the live buffers on one plane file.
    fn per_bo_max(&self) -> u64 {
        self.files.values().map(|&(_, n)| n).max().unwrap_or(0)
    }
}

/// How many live dmabuf wl_buffers one client may hold, and how many bytes of distinct plane
/// files (judgment-log 135, F8): past either, the client is ended.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct DmabufCaps {
    pub(crate) buffers: u64,
    pub(crate) bytes: u64,
}

impl DmabufCaps {
    /// J-10128: 16384 buffers (twice that in fds is 6 % of a 524288 limit), 8 GiB.
    pub(crate) const DEFAULT: Self = Self {
        buffers: 16384,
        bytes: 8 << 30,
    };
}

/// A new buffer would take its client past a cap.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum OverCap {
    #[error("too many dmabuf wl_buffers: {live} live (limit {limit})")]
    Buffers { live: u64, limit: u64 },
    #[error("too much dmabuf memory: {bytes} bytes of plane files (limit {limit})")]
    Bytes { bytes: u64, limit: u64 },
}

/// One client's live dmabuf wl_buffers, and the plane fds kokeWM keeps for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Holder {
    /// The client; `None` for the buffers whose client was not known.
    pub(crate) client: Option<ClientId>,
    pub(crate) live: u64,
    pub(crate) fds: u64,
    /// The live buffers by release state, as of the last sweep.
    pub(crate) never_attached: u64,
    pub(crate) attached_unreleased: u64,
    pub(crate) released_idle: u64,
    /// The bytes of the distinct plane files the live buffers are on.
    pub(crate) bytes: u64,
    /// The most live buffers on one plane file.
    pub(crate) per_bo_max: u64,
}

/// Of the live buffers looked at, those whose client let go of them: nothing but kokeWM's
/// fds refers to their first plane's file.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Freed {
    pub(crate) freed: u64,
    pub(crate) sampled: u64,
}

/// The clients' dmabufs by their weak references, each counted in the census as a live
/// buffer until its wl_buffer is destroyed, then as destroyed but alive if it is still alive
/// [`DESTROYED_ALIVE_AFTER`] later.
#[derive(Debug)]
pub(crate) struct DmabufBuffers {
    census: Census,
    entries: HashMap<WeakDmabuf, Entry>,
    clients: HashMap<Option<ClientId>, ClientBuffers>,
    /// kokeWM's plane fds on each file, until their dmabufs are gone.
    fds_on: HashMap<FileId, u64>,
    caps: DmabufCaps,
    /// Reads an fd's file references ([`fdinfo_count`]; a test's stand-in).
    references: fn(BorrowedFd<'_>) -> Option<u64>,
    /// Reads a buffer's plane files ([`plane_files`]; a test's stand-in).
    inspect: fn(&Dmabuf) -> Vec<PlaneFile>,
}

impl DmabufBuffers {
    /// None yet, counted in `census` (a kind with none is not listed).
    pub(crate) fn new(census: &Census) -> Self {
        Self {
            census: census.clone(),
            entries: HashMap::new(),
            clients: HashMap::new(),
            fds_on: HashMap::new(),
            caps: DmabufCaps::DEFAULT,
            references: fdinfo_count,
            inspect: plane_files,
        }
    }

    /// Caps of a test's in place of [`DmabufCaps::DEFAULT`].
    #[cfg(test)]
    pub(crate) fn set_caps(&mut self, caps: DmabufCaps) {
        self.caps = caps;
    }

    /// A test's stand-in for the fdinfo reader of the freed sample.
    #[cfg(test)]
    pub(crate) fn read_references_with(&mut self, references: fn(BorrowedFd<'_>) -> Option<u64>) {
        self.references = references;
    }

    /// A test's stand-in for the reader of a buffer's plane files.
    #[cfg(test)]
    fn inspect_planes_with(&mut self, inspect: fn(&Dmabuf) -> Vec<PlaneFile>) {
        self.inspect = inspect;
    }

    pub(crate) fn caps(&self) -> DmabufCaps {
        self.caps
    }

    /// The plane files of `d` if `client` may have it as one more live buffer (a buffer
    /// whose client is not known is under no cap). They are read once: a file the client's
    /// live buffers are on already counts at the size it was held at, never at a size read
    /// later (a memfd's can change).
    pub(crate) fn admit(
        &self,
        d: &Dmabuf,
        client: Option<&ClientId>,
    ) -> Result<AdmittedPlanes, OverCap> {
        let none = ClientBuffers::default();
        let held = self.clients.get(&client.cloned()).unwrap_or(&none);
        let mut files = (self.inspect)(d);
        held.at_held_sizes(&mut files);
        if client.is_some() {
            let live = held.live + 1;
            if live > self.caps.buffers {
                return Err(OverCap::Buffers {
                    live,
                    limit: self.caps.buffers,
                });
            }
            let bytes = held.bytes.saturating_add(held.new_bytes(&files));
            if bytes > self.caps.bytes {
                return Err(OverCap::Bytes {
                    bytes,
                    limit: self.caps.bytes,
                });
            }
        }
        Ok(AdmittedPlanes(files))
    }

    /// Counts `d`, the new dmabuf of `client` (its import check may be pending) on the
    /// plane files its admission counted, as a live buffer no commit attached yet. Its
    /// bytes are at most a cap's.
    pub(crate) fn created(&mut self, d: &Dmabuf, client: Option<ClientId>, planes: AdmittedPlanes) {
        let AdmittedPlanes(files) = planes;
        let bytes = files
            .iter()
            .fold(0, |sum: u64, f| sum.saturating_add(f.bytes))
            .min(self.caps.bytes);
        for file in &files {
            *self.fds_on.entry(file.id).or_default() += file.fds;
        }
        self.clients.entry(client.clone()).or_default().add(&files);
        let state = ReleaseState::NeverAttached;
        let entry = Entry {
            client,
            planes: u64::try_from(d.num_planes()).unwrap_or(u64::MAX),
            files,
            committed: None,
            state,
            destroyed: None,
            tracked: Some(self.census.track(DMABUF_BUFFERS)),
            split: Some(self.census.track_bytes(state.key(), bytes)),
        };
        self.entries.insert(d.weak(), entry);
    }

    /// Whether `client` holds half a cap's buffers or bytes (told once for its connection:
    /// `ClientWarning::DmabufHalfCap`).
    pub(crate) fn at_half(&self, client: &ClientId) -> bool {
        let caps = self.caps;
        self.clients.get(&Some(client.clone())).is_some_and(|held| {
            held.live.saturating_mul(2) >= caps.buffers
                || held.bytes.saturating_mul(2) >= caps.bytes
        })
    }

    /// A commit attached `d`: it counts as released once Smithay releases it after now.
    pub(crate) fn committed(&mut self, d: &Dmabuf) {
        if let Some(entry) = self.entries.get_mut(&d.weak()) {
            entry.committed = Some(d.releases());
        }
    }

    /// The `n` clients with the most live buffers, the most first (of as many, the one with
    /// more plane fds).
    pub(crate) fn holders(&self, n: usize) -> Vec<Holder> {
        let mut holders = self.all_holders();
        holders.sort_by(|a, b| b.live.cmp(&a.live).then(b.fds.cmp(&a.fds)));
        holders.truncate(n);
        holders
    }

    /// The live buffers of `client`, if it has any.
    pub(crate) fn holder_of(&self, client: &ClientId) -> Option<Holder> {
        let client = Some(client.clone());
        self.all_holders().into_iter().find(|h| h.client == client)
    }

    fn all_holders(&self) -> Vec<Holder> {
        let mut by_client: HashMap<Option<ClientId>, Holder> = HashMap::new();
        for entry in self.entries.values().filter(|e| e.destroyed.is_none()) {
            let holder = by_client.entry(entry.client.clone()).or_insert_with(|| {
                let held = self.clients.get(&entry.client);
                Holder {
                    client: entry.client.clone(),
                    live: 0,
                    fds: 0,
                    never_attached: 0,
                    attached_unreleased: 0,
                    released_idle: 0,
                    bytes: held.map_or(0, |c| c.bytes),
                    per_bo_max: held.map_or(0, ClientBuffers::per_bo_max),
                }
            });
            holder.live += 1;
            holder.fds = holder.fds.saturating_add(entry.planes);
            *match entry.state {
                ReleaseState::NeverAttached => &mut holder.never_attached,
                ReleaseState::AttachedUnreleased => &mut holder.attached_unreleased,
                ReleaseState::ReleasedIdle => &mut holder.released_idle,
            } += 1;
        }
        by_client.into_values().collect()
    }

    /// Of up to 64 live buffers of `client`, those nothing but kokeWM's fds refers to
    /// (judgment-log 135, J-10127): a buffer whose first plane's file tells no references
    /// (a memfd) is not looked at, and a GPU-imported one reads as held, its driver holding
    /// the file.
    pub(crate) fn freed(&self, client: &Option<ClientId>) -> Freed {
        let mut freed = Freed::default();
        let live = self
            .entries
            .iter()
            .filter(|(_, e)| e.destroyed.is_none() && e.client == *client);
        for (weak, entry) in live.take(FREED_SAMPLE) {
            let Some(d) = weak.upgrade() else {
                continue;
            };
            let (Some(first), Some(file)) = (d.handles().next(), entry.files.first()) else {
                continue;
            };
            let Some(references) = (self.references)(first) else {
                continue;
            };
            freed.sampled += 1;
            if references <= self.fds_on.get(&file.id).copied().unwrap_or(0) {
                freed.freed += 1;
            }
        }
        freed
    }

    /// The wl_buffer of `d` was destroyed at `now`: no longer a live buffer.
    pub(crate) fn destroyed(&mut self, d: &Dmabuf, now: MonoTime) {
        let Some(entry) = self.entries.get_mut(&d.weak()) else {
            return;
        };
        let was_live = entry.destroyed.is_none();
        entry.destroyed.get_or_insert(now);
        entry.tracked = None;
        entry.split = None;
        if was_live {
            let (client, files) = (entry.client.clone(), entry.files.clone());
            self.no_longer_live(&client, &files);
        }
    }

    /// A live buffer of `client` on `files` is no longer one.
    fn no_longer_live(&mut self, client: &Option<ClientId>, files: &[PlaneFile]) {
        if let MapEntry::Occupied(mut held) = self.clients.entry(client.clone()) {
            held.get_mut().remove(files);
            if held.get().live == 0 {
                held.remove();
            }
        }
    }

    /// Lets go of what `entry`, gone from the map, counted.
    fn forget(&mut self, entry: Entry) {
        if entry.destroyed.is_none() {
            self.no_longer_live(&entry.client, &entry.files);
        }
        for file in &entry.files {
            if let MapEntry::Occupied(mut on) = self.fds_on.entry(file.id) {
                *on.get_mut() = on.get().saturating_sub(file.fds);
                if *on.get() == 0 {
                    on.remove();
                }
            }
        }
    }

    /// Forgets the dmabufs that are gone (one whose import was rejected never had a
    /// wl_buffer).
    pub(crate) fn sweep_gone(&mut self) {
        let gone: Vec<WeakDmabuf> = self
            .entries
            .keys()
            .filter(|d| d.is_gone())
            .cloned()
            .collect();
        for d in gone {
            if let Some(entry) = self.entries.remove(&d) {
                self.forget(entry);
            }
        }
    }

    /// At `now`: forgets the dmabufs that are gone, counts the destroyed ones alive for
    /// [`DESTROYED_ALIVE_AFTER`] or longer, and each live one by its release state. Call
    /// about every second, and before a census whose split is to be of its moment.
    pub(crate) fn sweep(&mut self, now: MonoTime) {
        self.sweep_gone();
        for (d, entry) in &mut self.entries {
            let held = entry
                .destroyed
                .is_some_and(|at| now.saturating_duration_since(at) >= DESTROYED_ALIVE_AFTER);
            if held && entry.tracked.is_none() {
                entry.tracked = Some(self.census.track(DMABUF_DESTROYED_ALIVE));
            }
            if entry.destroyed.is_none()
                && let Some(d) = d.upgrade()
            {
                entry.state = ReleaseState::of(entry.committed, d.releases());
                if let Some(split) = &mut entry.split {
                    split.move_to(entry.state.key());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use smithay::backend::allocator::{Allocator, Fourcc, Modifier};
    use smithay::reexports::wayland_server::Display;

    use super::*;
    use crate::app::client::ClientState;
    use crate::testkit::memfd::MemfdAllocator;

    fn dmabuf() -> Dmabuf {
        MemfdAllocator::new()
            .create_buffer(4, 4, Fourcc::Argb8888, &[Modifier::Linear])
            .expect("a memfd dmabuf")
    }

    fn at(millis: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(1_000_000 + millis))
    }

    fn counts(census: &Census) -> (u64, u64) {
        let snapshot = census.snapshot();
        (
            snapshot.count(DMABUF_BUFFERS),
            snapshot.count(DMABUF_DESTROYED_ALIVE),
        )
    }

    #[test]
    fn a_live_buffer_counts_until_its_dmabuf_is_gone() {
        let census = Census::default();
        let mut buffers = DmabufBuffers::new(&census);
        let (kept, gone) = (dmabuf(), dmabuf());
        create(&mut buffers, &kept, None);
        create(&mut buffers, &gone, None);
        let both = counts(&census);
        drop(gone);

        buffers.sweep(at(0));

        assert_eq!((both, counts(&census)), ((2, 0), (1, 0)));
    }

    #[test]
    fn a_destroyed_buffer_is_no_longer_live() {
        let census = Census::default();
        let mut buffers = DmabufBuffers::new(&census);
        let d = dmabuf();
        create(&mut buffers, &d, None);

        buffers.destroyed(&d, at(0));
        buffers.sweep(at(1999));

        assert_eq!(counts(&census), (0, 0));
    }

    #[test]
    fn a_destroyed_buffer_alive_two_seconds_later_counts_as_held() {
        let census = Census::default();
        let mut buffers = DmabufBuffers::new(&census);
        let (held, let_go) = (dmabuf(), dmabuf());
        create(&mut buffers, &held, None);
        create(&mut buffers, &let_go, None);
        buffers.destroyed(&held, at(0));
        buffers.destroyed(&let_go, at(0));
        drop(let_go);

        buffers.sweep(at(2000));
        buffers.sweep(at(3000));
        let while_held = counts(&census);
        drop(held);
        buffers.sweep(at(4000));

        assert_eq!((while_held, counts(&census)), ((0, 1), (0, 0)));
    }

    #[test]
    fn a_buffer_never_counted_is_ignored_at_its_destruction() {
        let census = Census::default();
        let mut buffers = DmabufBuffers::new(&census);
        let d = dmabuf();

        buffers.destroyed(&d, at(0));
        buffers.sweep(at(5000));

        assert_eq!(counts(&census), (0, 0));
    }

    /// A client of a display of its own, for the buffers' clients.
    struct Clients {
        display: Display<()>,
        _ends: Vec<UnixStream>,
    }

    impl Clients {
        fn new() -> Self {
            Self {
                display: Display::new().expect("a display"),
                _ends: Vec::new(),
            }
        }

        fn client(&mut self, census: &Census) -> ClientId {
            let (server, client) = UnixStream::pair().expect("a socket pair");
            self._ends.push(client);
            let state = Arc::new(ClientState::new(census).expect("a client's state"));
            self.display
                .handle()
                .insert_client(server, state)
                .expect("a client")
                .id()
        }
    }

    /// A two-plane (NV12) stand-in, each plane in a memfd of its own.
    fn two_planes() -> Dmabuf {
        let plane = || {
            let fd = rustix::fs::memfd_create("two-planes", rustix::fs::MemfdFlags::CLOEXEC)
                .expect("a memfd");
            rustix::fs::ftruncate(&fd, 16).expect("its size");
            fd
        };
        let mut builder = Dmabuf::builder(
            (4, 4),
            Fourcc::Nv12,
            Modifier::Linear,
            smithay::backend::allocator::dmabuf::DmabufFlags::empty(),
        );
        assert!(builder.add_plane(plane(), 0, 4) && builder.add_plane(plane(), 0, 4));
        builder.build().expect("a two-plane dmabuf")
    }

    /// F2 (judgment-log 135, J-10121): the clients holding the most live buffers come first,
    /// each with its live buffers and their plane fds; destroyed buffers are no client's.
    #[test]
    fn the_holders_are_the_clients_with_the_most_live_buffers() {
        let census = Census::default();
        let mut clients = Clients::new();
        let (a, b, c) = (
            clients.client(&census),
            clients.client(&census),
            clients.client(&census),
        );
        let mut buffers = DmabufBuffers::new(&census);
        let of_a = [dmabuf(), dmabuf(), two_planes()];
        let of_b = [two_planes()];
        let of_c = [dmabuf(), dmabuf(), dmabuf(), dmabuf()];
        for d in &of_a {
            create(&mut buffers, d, Some(&a));
        }
        create(&mut buffers, &of_b[0], Some(&b));
        for d in &of_c {
            create(&mut buffers, d, Some(&c));
        }
        for d in &of_c[..2] {
            buffers.destroyed(d, at(0));
        }

        let holders = buffers.holders(2);

        let counts = |h: &Holder| (h.client.clone(), h.live, h.fds);
        assert_eq!(
            holders.iter().map(counts).collect::<Vec<_>>(),
            [(Some(a), 3, 4), (Some(c), 2, 2)]
        );
        assert_eq!(
            counts(&buffers.holders(5)[2]),
            (Some(b), 1, 2),
            "b, with one live buffer, comes last"
        );
        assert_eq!(buffers.holders(5).len(), 3);
    }

    /// A memfd of `len` bytes, standing in for a dma-buf's file.
    fn file(len: u64) -> std::os::fd::OwnedFd {
        let fd = rustix::fs::memfd_create("plane-file", rustix::fs::MemfdFlags::CLOEXEC)
            .expect("a memfd");
        rustix::fs::ftruncate(&fd, len).expect("its size");
        fd
    }

    /// A one-plane dmabuf on a copy of `file`'s fd: the same file, as a client's buffers on
    /// one BO.
    fn on(file: &std::os::fd::OwnedFd) -> Dmabuf {
        let mut builder = Dmabuf::builder(
            (4, 4),
            Fourcc::Argb8888,
            Modifier::Linear,
            smithay::backend::allocator::dmabuf::DmabufFlags::empty(),
        );
        assert!(builder.add_plane(file.try_clone().expect("a copy"), 0, 16));
        builder.build().expect("a dmabuf")
    }

    /// F3 and F8 (judgment-log 135, J-10125, J-10128): a client's bytes are its live
    /// buffers' distinct plane files, each counted once however many buffers are on it, and
    /// `per_bo_max` the most buffers on one; the census counts each buffer's own files.
    #[test]
    fn a_clients_bytes_are_its_distinct_plane_files() {
        let census = Census::default();
        let mut clients = Clients::new();
        let a = clients.client(&census);
        let mut buffers = DmabufBuffers::new(&census);
        let (shared, own) = (file(4096), file(1024));
        let of_a = [on(&shared), on(&shared), on(&own)];
        for d in &of_a {
            create(&mut buffers, d, Some(&a));
        }

        let holder = buffers.holder_of(&a).expect("a holds buffers");

        assert_eq!((holder.live, holder.bytes, holder.per_bo_max), (3, 5120, 2));
        let snapshot = census.snapshot();
        assert_eq!(
            (
                snapshot.count(DMABUF_NEVER_ATTACHED),
                snapshot.bytes(DMABUF_NEVER_ATTACHED)
            ),
            (3, 4096 + 4096 + 1024)
        );
        buffers.destroyed(&of_a[0], at(0));
        let holder = buffers.holder_of(&a).expect("a holds buffers");
        assert_eq!((holder.live, holder.bytes, holder.per_bo_max), (2, 5120, 1));
        buffers.destroyed(&of_a[1], at(0));
        let holder = buffers.holder_of(&a).expect("a holds a buffer");
        assert_eq!(
            (holder.live, holder.bytes),
            (1, 1024),
            "the shared file is let go"
        );
    }

    /// F8 (J-10128): a buffer on a file the client's live buffers are on already adds no
    /// bytes; the count cap counts the buffer asked for.
    #[test]
    fn the_caps_count_the_buffer_asked_for_and_only_new_files() {
        let census = Census::default();
        let mut clients = Clients::new();
        let a = clients.client(&census);
        let mut buffers = DmabufBuffers::new(&census);
        buffers.set_caps(DmabufCaps {
            buffers: 2,
            bytes: 4096,
        });
        let (shared, other) = (file(4096), file(1));
        let first = on(&shared);
        create(&mut buffers, &first, Some(&a));

        assert_eq!(
            buffers.admit(&on(&shared), Some(&a)).err(),
            None,
            "no new bytes"
        );
        assert_eq!(
            buffers.admit(&on(&other), Some(&a)).err(),
            Some(OverCap::Bytes {
                bytes: 4097,
                limit: 4096
            })
        );
        create(&mut buffers, &on(&shared), Some(&a));
        assert_eq!(
            buffers.admit(&on(&shared), Some(&a)).err(),
            Some(OverCap::Buffers { live: 3, limit: 2 })
        );
        assert_eq!(
            OverCap::Buffers { live: 3, limit: 2 }.to_string(),
            "too many dmabuf wl_buffers: 3 live (limit 2)"
        );
    }

    /// The freed sample's stand-in reader: the references a file of its size has, as the
    /// test makes them (`None`: a file that tells none).
    fn references_by_size(fd: std::os::fd::BorrowedFd<'_>) -> Option<u64> {
        match rustix::fs::fstat(fd).expect("a file").st_size {
            16 => Some(1),
            32 | 64 => Some(2),
            _ => None,
        }
    }

    /// F3 (J-10127): a live buffer whose first plane's file nothing but kokeWM's fds refers
    /// to (of any client's buffers) is freed by its client; one with another reference is
    /// not; one whose file tells no references is not looked at.
    #[test]
    fn the_freed_sample_compares_a_files_references_with_kokewms_fds() {
        let census = Census::default();
        let mut clients = Clients::new();
        let (a, b) = (clients.client(&census), clients.client(&census));
        let mut buffers = DmabufBuffers::new(&census);
        buffers.read_references_with(references_by_size);
        // 16: kokeWM's fd alone; 32: the client's fd too; 48: tells none; 64: kokeWM's two
        // fds, of a's buffer and b's.
        let files = [file(16), file(32), file(48), file(64)];
        let of_a: Vec<Dmabuf> = files.iter().map(on).collect();
        for d in &of_a {
            create(&mut buffers, d, Some(&a));
        }
        let of_b = on(&files[3]);
        create(&mut buffers, &of_b, Some(&b));
        let freed = |buffers: &DmabufBuffers, client: &ClientId| {
            let freed = buffers.freed(&Some(client.clone()));
            (freed.freed, freed.sampled)
        };

        assert_eq!(freed(&buffers, &a), (2, 3));
        assert_eq!(freed(&buffers, &b), (1, 1));
        drop(of_b);
        buffers.sweep_gone();
        assert_eq!(
            freed(&buffers, &a),
            (1, 3),
            "the 64-byte file has one fd of kokeWM's left for its two references"
        );
    }

    /// The size a client's plane file has now, as the stand-in reader of
    /// [`a_plane_file_its_client_holds_counts_at_its_held_size`] reports it.
    static HELD_FILE_SIZE: AtomicU64 = AtomicU64::new(4096);
    /// The same, for [`a_plane_file_grown_after_its_admission_counts_at_its_admitted_size`].
    static ADMITTED_FILE_SIZE: AtomicU64 = AtomicU64::new(4096);

    /// `d`'s plane files, each of `size` bytes: a memfd its client resized.
    fn planes_sized(d: &Dmabuf, size: &AtomicU64) -> Vec<PlaneFile> {
        let mut files = plane_files(d);
        for file in &mut files {
            file.bytes = size.load(Ordering::SeqCst);
        }
        files
    }

    /// G1c-sync-1: a client that grows a plane file it holds (a memfd: the import check
    /// comes later) adds nothing: its later buffers on it count at the size it was held
    /// at, never at a later one, so the census cannot overflow.
    #[test]
    fn a_plane_file_its_client_holds_counts_at_its_held_size() {
        let census = Census::default();
        let mut clients = Clients::new();
        let a = clients.client(&census);
        let mut buffers = DmabufBuffers::new(&census);
        buffers.inspect_planes_with(|d| planes_sized(d, &HELD_FILE_SIZE));
        let shared = file(4096);
        let mut of_a = vec![on(&shared)];
        create(&mut buffers, &of_a[0], Some(&a));

        HELD_FILE_SIZE.store(1 << 62, Ordering::SeqCst);
        for _ in 0..4 {
            of_a.push(on(&shared));
            create(&mut buffers, of_a.last().expect("a buffer"), Some(&a));
        }

        let snapshot = census.snapshot();
        assert_eq!(
            (
                snapshot.count(DMABUF_NEVER_ATTACHED),
                snapshot.bytes(DMABUF_NEVER_ATTACHED)
            ),
            (5, 5 * 4096)
        );
        let holder = buffers.holder_of(&a).expect("a holds buffers");
        assert_eq!((holder.live, holder.bytes), (5, 4096));
    }

    /// G1c-sync-1: a plane file grown between its buffer's admission and its count counts at
    /// the size it was admitted at.
    #[test]
    fn a_plane_file_grown_after_its_admission_counts_at_its_admitted_size() {
        let census = Census::default();
        let mut clients = Clients::new();
        let a = clients.client(&census);
        let mut buffers = DmabufBuffers::new(&census);
        buffers.inspect_planes_with(|d| planes_sized(d, &ADMITTED_FILE_SIZE));
        let d = on(&file(4096));

        let planes = buffers.admit(&d, Some(&a)).expect("admitted");
        ADMITTED_FILE_SIZE.store(1 << 62, Ordering::SeqCst);
        buffers.created(&d, Some(a.clone()), planes);

        assert_eq!(census.snapshot().bytes(DMABUF_NEVER_ATTACHED), 4096);
        let holder = buffers.holder_of(&a).expect("a holds a buffer");
        assert_eq!(holder.bytes, 4096);
    }

    /// G1c-sync-1: a buffer whose client was not known (none to cap) counts at most a cap's
    /// bytes, however large its plane files say they are.
    #[test]
    fn a_buffer_of_no_known_client_counts_at_most_a_caps_bytes() {
        let census = Census::default();
        let mut buffers = DmabufBuffers::new(&census);
        buffers.inspect_planes_with(|d| {
            let size = AtomicU64::new(1 << 62);
            planes_sized(d, &size)
        });
        let shared = file(4096);
        let of_none: Vec<Dmabuf> = (0..5).map(|_| on(&shared)).collect();

        for d in &of_none {
            create(&mut buffers, d, None);
        }

        let caps = buffers.caps();
        assert_eq!(
            census.snapshot().bytes(DMABUF_NEVER_ATTACHED),
            5 * caps.bytes
        );
    }

    /// Admits `d`, a new buffer of `client`, and counts it.
    fn create(buffers: &mut DmabufBuffers, d: &Dmabuf, client: Option<&ClientId>) {
        let planes = buffers.admit(d, client).expect("admitted");
        buffers.created(d, client.cloned(), planes);
    }

    #[test]
    fn the_registry_holds_no_dmabuf() {
        let census = Census::default();
        let mut buffers = DmabufBuffers::new(&census);
        let d = dmabuf();
        let weak = d.weak();
        create(&mut buffers, &d, None);

        drop(d);

        assert!(weak.is_gone());
    }
}

/// The census through a compositor (L2): `zwp_linux_buffer_params_v1` and `wl_buffer.destroy`
/// of a client, with the fixture's import check.
#[cfg(all(test, feature = "testkit"))]
mod fixture_tests {
    use std::time::Duration;

    use koke_time::MonoTime;

    use crate::app::census_keys::{DMABUF_BUFFERS, DMABUF_DESTROYED_ALIVE};
    use crate::testkit::client::{DMABUF_PLANE_LEN, DmabufCreate, TestClient};
    use crate::testkit::fixture::Fixture;

    fn plane() -> std::os::fd::OwnedFd {
        let fd = rustix::fs::memfd_create("dmabuf-buffers", rustix::fs::MemfdFlags::CLOEXEC)
            .expect("a memfd");
        rustix::fs::ftruncate(&fd, DMABUF_PLANE_LEN).expect("its size");
        fd
    }

    fn later(secs: u64) -> MonoTime {
        let now = koke_time::Clock::now(&crate::app::clock::MonotonicClock);
        now.checked_add(Duration::from_secs(secs)).expect("a time")
    }

    fn lines(fixture: &Fixture) -> (u64, u64) {
        let census = fixture.census();
        (
            census.count(DMABUF_BUFFERS),
            census.count(DMABUF_DESTROYED_ALIVE),
        )
    }

    fn created(
        fixture: &mut Fixture,
        client: &mut TestClient,
        n: usize,
    ) -> Vec<crate::testkit::client::ClientBuffer> {
        let buffers = (0..n)
            .map(|_| {
                client
                    .create_dmabuf(plane(), DmabufCreate::Immediate)
                    .expect("a dmabuf")
            })
            .collect();
        fixture.roundtrip(client).expect("a roundtrip");
        buffers
    }

    #[test]
    fn a_destroyed_wl_buffer_has_its_imports_forgotten_after_dispatch() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let buffers = created(&mut fixture, &mut client, 2);
        drop(fixture.state_mut().take_deferred());

        client.destroy_dmabuf(buffers[0]).expect("destroyed");
        fixture.dispatch_requests(&client).expect("dispatched");

        let forgotten = fixture.state_mut().take_deferred().forgotten_dmabufs;
        assert_eq!(forgotten.len(), 1);
        assert!(forgotten[0].is_gone(), "nothing of kokeWM's holds it");
    }

    #[test]
    fn live_dmabuf_buffers_are_counted_until_destroyed() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let buffers = created(&mut fixture, &mut client, 3);
        let live = lines(&fixture);

        client.destroy_dmabuf(buffers[1]).expect("destroyed");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        fixture.state_mut().sweep_dmabuf_buffers(later(3));

        assert_eq!((live, lines(&fixture)), ((3, 0), (2, 0)));
    }

    /// A `create` the import check rejects makes no wl_buffer: once answered, its dmabuf
    /// counts no more, without waiting for the idle maintenance.
    #[test]
    fn a_rejected_import_is_no_live_buffer_once_answered() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        fixture.reject_dmabuf_imports(true);

        let rejected = client
            .create_dmabuf(plane(), DmabufCreate::Async)
            .expect("a dmabuf");
        fixture.roundtrip(&mut client).expect("answered");
        // The idle that forgets the gone dmabuf runs in the loop's next iteration.
        fixture.settle(&mut [&mut client]).expect("settled");

        assert_eq!(
            client.buffer_state(rejected),
            Some(crate::testkit::client::BufferState::Failed)
        );
        assert_eq!(lines(&fixture), (0, 0));
    }

    /// A dmabuf something of kokeWM's still holds after its client disconnected is told
    /// apart from a client's: the disconnect destroys its wl_buffer, so it counts as
    /// destroyed but alive, not as a live buffer.
    #[test]
    fn a_dmabuf_held_past_its_clients_disconnect_counts_as_destroyed_alive() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        client
            .create_dmabuf(plane(), DmabufCreate::Immediate)
            .expect("a dmabuf");
        fixture.dispatch_requests(&client).expect("dispatched");
        let imports = fixture.state_mut().take_deferred().dmabuf_imports;
        let held = imports[0].dmabuf.clone();
        fixture.state_mut().defer_dmabuf_imports(imports);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let live = lines(&fixture);

        drop(client);
        fixture.settle(&mut []).expect("settled");
        fixture.state_mut().sweep_dmabuf_buffers(later(3));
        let held_lines = lines(&fixture);
        drop(held);
        fixture.state_mut().sweep_dmabuf_buffers(later(4));

        assert_eq!(
            (live, held_lines, lines(&fixture)),
            ((1, 0), (0, 1), (0, 0))
        );
    }

    #[test]
    fn a_disconnect_returns_the_lines_to_zero() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        created(&mut fixture, &mut client, 4);

        drop(client);
        fixture.settle(&mut []).expect("settled");
        fixture.state_mut().sweep_dmabuf_buffers(later(3));

        assert_eq!(lines(&fixture), (0, 0));
    }
}
