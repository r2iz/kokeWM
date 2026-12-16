// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's open files against its soft limit (judgment-log 135, F2): sampled every second by
//! the idle maintenance ([`FdSampler`]), and told once per rise past 50, 75 and 90 % of the
//! limit ([`FdPressure`]; a WARN, an ERROR at 90 %), with the clients that hold the most live
//! dmabuf wl_buffers; told once more when back at 45 % or less. A level is told again only
//! after the count fell 5 points below it. The lines hold counts and pids only, never a title
//! or a client's name (m2-plan 3.40).
//!
//! `open files near the limit level=50 fds=10000 limit=20000 percent=50 dmabuf_buffers=4
//! top=pid:1234,live:3,never:0,unreleased:1,released_idle:2,queued:0,fds:3,…` (the clients'
//! lines are `app::dmabuf::holders`').
//!
//! At 90 % or more, at most once per 10 s, the client that holds the most fds (its live
//! dmabufs' planes and its other objects', `app::client_fds`; judgment-log 145, C6-2) is ended
//! with `wl_display.error(no_memory)` if it holds a quarter of kokeWM's open fds or more;
//! otherwise an ERROR tells that none does, and no client is ended: the fds are not a
//! client's (judgment-log 135, F8). That ERROR is told once per rise to 90 %, the later ones
//! at DEBUG (judgment-log 135.7). At each sample while kokeWM holds as many fds as a client's
//! objects may, a client whose objects hold more ([`client_fds::BUDGET`]) is ended so too; a
//! sample in which one is ended sheds none, since its count is from before that client goes
//! (the next sample's is after). A client ended so is dispatched at once ([`follow_sample`]),
//! which lets go of what it held. Every bound is a connection's: one program may open many,
//! and the shed weighs each alone.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use koke_time::{Clock as _, MonoTime};
use rustix::fs::{Dir, Mode, OFlags};
use smithay::reexports::wayland_server::Display;
use smithay::reexports::wayland_server::backend::ClientId;

use super::State;
use super::census_keys::DMABUF_BUFFERS;
use super::client_fds::{self, ObjectFds};

/// The levels told, in percent of the soft limit, lowest first.
pub(crate) const LEVELS: [u64; 3] = [50, 75, 90];
/// How far below a level the count falls before the level is told again.
const EASE_BY: u64 = 5;
/// How often the fds are listed where `stat` does not count them (Linux before 6.2).
const LISTING_EVERY: Duration = Duration::from_secs(10);
/// The share of kokeWM's open fds, in 1/n, that the top holder holds at least to be ended.
const SHED_SHARE: u64 = 4;
/// How often a client may be ended for the fds, at most.
const SHED_EVERY: Duration = Duration::from_secs(10);
/// How many of the clients whose objects hold the most fds the rise lines name.
const TOP_OBJECT_HOLDERS: usize = 3;
/// How few fds left below the limit count as being at it: other threads and the client
/// sockets take and let go of a few between a failure and its sample.
const AT_THE_LIMIT: u64 = 16;

/// kokeWM's open fds and its soft limit, read together.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct FdSample {
    pub(crate) open: u64,
    pub(crate) limit: u64,
}

impl FdSample {
    /// This process's, now; `None` for what cannot be read.
    pub(crate) fn of_self() -> Option<Self> {
        Some(Self {
            open: open_fds()?,
            limit: soft_limit()?,
        })
    }

    /// How much of the limit is open, in whole percent (rounded down).
    pub(crate) fn percent(self) -> u64 {
        self.open
            .saturating_mul(100)
            .checked_div(self.limit)
            .unwrap_or(100)
    }

    /// Whether no more than [`AT_THE_LIMIT`] fds are left below the limit: what fails to
    /// get an fd now fails for want of one, whatever error it tells (judgment-log 135.7).
    pub(crate) fn at_the_limit(self) -> bool {
        self.limit.saturating_sub(self.open) <= AT_THE_LIMIT
    }

    fn at_least(self, percent: u64) -> bool {
        self.open.saturating_mul(100) >= self.limit.saturating_mul(percent)
    }

    fn at_most(self, percent: u64) -> bool {
        self.open.saturating_mul(100) <= self.limit.saturating_mul(percent)
    }
}

/// This process's open fds: the size `stat` gives `/proc/self/fd` (its count since Linux
/// 6.2: no fd is opened to read it, so it reads under EMFILE too), else the directory's
/// entries, listed through the directory kept open since the first listing ([`listing_count`]).
pub(crate) fn open_fds() -> Option<u64> {
    open_fds_counted_by(stat_count)
}

/// [`open_fds`] with `stat` for the count `stat` gives (a test's stand-in for an older
/// kernel's 0).
fn open_fds_counted_by(stat: fn() -> Option<u64>) -> Option<u64> {
    match stat() {
        Some(count) if count > 0 => Some(count),
        _ => listing_count(),
    }
}

fn stat_count() -> Option<u64> {
    let stat = rustix::fs::stat("/proc/self/fd").ok()?;
    u64::try_from(stat.st_size).ok()
}

/// The entries of `/proc/self/fd`, read through the directory opened at the first listing
/// and kept (`O_CLOEXEC`), so that a listing at the limit needs no new fd (judgment-log 145,
/// C6-6); its own fd is one of them, being open. `None` while it cannot be opened.
fn listing_count() -> Option<u64> {
    static KEPT: Mutex<Option<Dir>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.is_none() {
        let fd = rustix::fs::open(
            "/proc/self/fd",
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .ok()?;
        *kept = Some(Dir::new(fd).ok()?);
    }
    let dir = kept.as_mut()?;
    dir.rewind();
    let mut count = 0u64;
    while let Some(entry) = dir.read() {
        if !matches!(entry.ok()?.file_name().to_bytes(), b"." | b"..") {
            count += 1;
        }
    }
    Some(count)
}

/// This process's soft open-file limit; `None` if unlimited.
pub(crate) fn soft_limit() -> Option<u64> {
    rustix::process::getrlimit(rustix::process::Resource::Nofile).current
}

/// When the idle maintenance samples the fds: every time, where `stat` counts them, else every
/// [`LISTING_EVERY`] (a listing of 20,000 fds takes milliseconds).
#[derive(Debug, Default)]
pub(crate) struct FdSampler {
    listing_due: Option<MonoTime>,
}

impl FdSampler {
    /// The sample due at `now`, if one is.
    pub(crate) fn sample(&mut self, now: MonoTime) -> Option<FdSample> {
        let limit = soft_limit()?;
        let open = match stat_count() {
            Some(count) if count > 0 => count,
            _ => {
                if self.listing_due.is_some_and(|due| now < due) {
                    return None;
                }
                self.listing_due = now.checked_add(LISTING_EVERY);
                listing_count()?
            }
        };
        Some(FdSample { open, limit })
    }
}

/// What a sample changed of the pressure.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum PressureChange {
    /// The count rose to this level (the highest it passed) since it was last told.
    Rose(u64),
    /// The count fell back to 45 % or less after a level was told.
    Eased,
}

/// Which levels were told and not yet eased below, and when a client was last ended for the
/// fds.
#[derive(Debug, Default)]
pub(crate) struct FdPressure {
    told: [bool; LEVELS.len()],
    shed_at: Option<MonoTime>,
    /// Whether a shed that ended no client was told since the count rose to the highest
    /// level.
    none_ended_told: bool,
    /// A test's budget of a client's object fds in place of [`client_fds::BUDGET`].
    object_fds_budget: Option<u64>,
}

impl FdPressure {
    /// What `sample` changes: the highest level it reaches that was not told (or was eased
    /// below since), or an ease back to 45 % after one was told.
    pub(crate) fn observe(&mut self, sample: FdSample) -> Option<PressureChange> {
        let mut eased = false;
        for (told, level) in self.told.iter_mut().zip(LEVELS) {
            if *told && sample.at_most(level - EASE_BY) {
                *told = false;
                eased |= level == LEVELS[0];
                self.none_ended_told &= level != LEVELS[LEVELS.len() - 1];
            }
        }
        let mut rose = None;
        for (told, level) in self.told.iter_mut().zip(LEVELS) {
            if !*told && sample.at_least(level) {
                *told = true;
                rose = Some(level);
            }
        }
        rose.map(PressureChange::Rose)
            .or(eased.then_some(PressureChange::Eased))
    }

    /// Whether `sample` at `now` calls for the shed: at the highest level, and none in the
    /// last [`SHED_EVERY`].
    fn shed_due(&mut self, sample: FdSample, now: MonoTime) -> bool {
        let due = sample.at_least(LEVELS[LEVELS.len() - 1])
            && self
                .shed_at
                .is_none_or(|at| now.saturating_duration_since(at) >= SHED_EVERY);
        if due {
            self.shed_at = Some(now);
        }
        due
    }

    /// The fds a client's objects may hold.
    fn object_fds_budget(&self) -> u64 {
        self.object_fds_budget.unwrap_or(client_fds::BUDGET)
    }

    /// Whether a shed that ends no client is told as an ERROR: the first since the count
    /// rose to the highest level; the later ones go to DEBUG until it falls 5 points below
    /// that level and rises to it again (judgment-log 135.7).
    fn tell_none_ended(&mut self) -> bool {
        !std::mem::replace(&mut self.none_ended_told, true)
    }
}

/// A count of the line, or `unknown`.
struct Count(Option<u64>);

impl fmt::Display for Count {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(count) => write!(f, "{count}"),
            None => f.write_str("unknown"),
        }
    }
}

impl State {
    /// kokeWM's open files were sampled (every second, `Runtime::maintain`, through
    /// [`follow_sample`]): a rise past a level of the limit is told with the clients that hold
    /// the most, an ease back below them once; a client whose objects hold more fds than
    /// their budget is ended; else, at 90 % or more, at most once per 10 s, the client holding
    /// the most fds is ended if it holds a quarter of them (F8). Returns the clients it ended.
    pub(crate) fn fds_sampled(&mut self, sample: FdSample) -> Vec<ClientId> {
        self.tell_fd_pressure(sample);
        let mut ended = self.end_clients_past_object_fds_budget(sample);
        if ended.is_empty() && self.fd_pressure.shed_due(sample, self.clock.now()) {
            ended.extend(self.shed_top_fd_holder(sample));
        }
        ended
    }

    /// A test's budget of a client's object fds in place of [`client_fds::BUDGET`].
    #[cfg(test)]
    pub(crate) fn set_object_fds_budget(&mut self, budget: u64) {
        self.fd_pressure.object_fds_budget = Some(budget);
    }

    /// Ends each client whose objects hold more fds than their budget (judgment-log 145,
    /// C6-2), looked for only while kokeWM holds that many: no client holds more than kokeWM.
    fn end_clients_past_object_fds_budget(&mut self, sample: FdSample) -> Vec<ClientId> {
        let budget = self.fd_pressure.object_fds_budget();
        if sample.open < budget {
            return Vec::new();
        }
        let mut ended = Vec::new();
        for (client, objects) in client_fds::survey(&self.display) {
            let fds = objects.fds();
            if fds <= budget {
                continue;
            }
            tracing::warn!(
                objects = %objects.line(&client, &self.display),
                budget,
                "a client is ended: past its budget of fds for its objects (no_memory)"
            );
            crate::protocols::no_memory::end_client(
                &self.display,
                &client,
                format!(
                    "too many file descriptors held for this client's objects: {fds} \
                     (limit {budget})"
                ),
            );
            ended.push(client);
        }
        ended
    }

    fn tell_fd_pressure(&mut self, sample: FdSample) {
        let Some(change) = self.fd_pressure.observe(sample) else {
            return;
        };
        let (fds, limit, percent) = (sample.open, sample.limit, sample.percent());
        match change {
            PressureChange::Eased => {
                tracing::info!(fds, limit, percent, "open files eased below the levels");
            }
            PressureChange::Rose(level) => {
                let dmabuf_buffers = self.census.snapshot().count(DMABUF_BUFFERS);
                let top = self.top_dmabuf_holders();
                let objects_top = self.top_object_fds_holders();
                if level >= LEVELS[LEVELS.len() - 1] {
                    tracing::error!(
                        level,
                        fds,
                        limit,
                        percent,
                        dmabuf_buffers,
                        top = %top,
                        objects_top = %objects_top,
                        "open files near the limit"
                    );
                } else {
                    tracing::warn!(
                        level,
                        fds,
                        limit,
                        percent,
                        dmabuf_buffers,
                        top = %top,
                        objects_top = %objects_top,
                        "open files near the limit"
                    );
                }
            }
        }
    }

    /// Tells, once for a run of failed presents on `connector`, that presenting fails because
    /// kokeWM is out of fds (`app::present_failures`), with what holds them: the session goes
    /// on, and ends only if they fail so for `gives_up_after` (judgment-log 135, F7).
    pub(crate) fn log_presents_out_of_fds(&self, connector: &str, gives_up_after: Duration) {
        let sample = FdSample::of_self();
        tracing::warn!(
            connector,
            fds = %Count(sample.map(|s| s.open)),
            limit = %Count(sample.map(|s| s.limit)),
            dmabuf_buffers = self.census.snapshot().count(DMABUF_BUFFERS),
            top = %self.top_dmabuf_holders(),
            gives_up_after_s = gives_up_after.as_secs(),
            "presenting fails: kokeWM is out of open files; retrying"
        );
    }

    /// kokeWM's open fds are at 90 % of `sample`'s limit or more: the client holding the most
    /// fds (its live dmabufs' planes and its objects') is ended if it holds a quarter of them
    /// or more; else none is (J-10130, judgment-log 145, C6-2). Returns the client ended.
    fn shed_top_fd_holder(&mut self, sample: FdSample) -> Option<ClientId> {
        let (fds, limit) = (sample.open, sample.limit);
        let top = self
            .top_fd_holder()
            .filter(|holder| holder.fds.saturating_mul(SHED_SHARE) >= fds);
        let Some(top) = top else {
            if self.fd_pressure.tell_none_ended() {
                tracing::error!(
                    fds,
                    limit,
                    top = %self.top_dmabuf_holders(),
                    "kokeWM is out of open files, and no client holds a quarter of them: none is ended"
                );
            } else {
                tracing::debug!(fds, limit, "kokeWM is out of open files; none is ended");
            }
            return None;
        };
        let holder = self.dmabuf_buffers.holder_of(&top.client).map_or_else(
            || "none".to_owned(),
            |h| self.dmabuf_holder_line(h).to_string(),
        );
        tracing::error!(
            fds,
            limit,
            holder = %holder,
            objects = %top.objects.line(&top.client, &self.display),
            "kokeWM is out of open files: the client holding the most is ended (no_memory)"
        );
        crate::protocols::no_memory::end_client(
            &self.display,
            &top.client,
            "kokeWM is out of file descriptors; this client holds the most".to_owned(),
        );
        Some(top.client)
    }

    /// The client not ended that holds the most fds: its live dmabufs' plane fds and its
    /// objects' (of as many, the one whose dmabufs hold more bytes). A client ended and not
    /// cleaned up yet (ended elsewhere, outside a dispatch) still holds its dmabufs: it is
    /// passed over.
    fn top_fd_holder(&self) -> Option<FdHolder> {
        let mut live = HashSet::new();
        self.display.backend_handle().with_all_clients(|client| {
            live.insert(client);
        });
        let mut by_client: HashMap<ClientId, (u64, u64, ObjectFds)> = HashMap::new();
        for holder in self.dmabuf_buffers.holders(usize::MAX) {
            if let Some(client) = holder.client.filter(|client| live.contains(client)) {
                let entry = by_client.entry(client).or_default();
                (entry.0, entry.1) = (holder.fds, holder.bytes);
            }
        }
        for (client, objects) in client_fds::survey(&self.display) {
            by_client.entry(client).or_default().2 = objects;
        }
        by_client
            .into_iter()
            .map(|(client, (dmabuf_fds, bytes, objects))| {
                let fds = dmabuf_fds.saturating_add(objects.fds());
                (
                    FdHolder {
                        client,
                        fds,
                        objects,
                    },
                    bytes,
                )
            })
            .filter(|(holder, _)| holder.fds > 0)
            .max_by(|(a, a_bytes), (b, b_bytes)| a.fds.cmp(&b.fds).then(a_bytes.cmp(b_bytes)))
            .map(|(holder, _)| holder)
    }

    /// The clients whose objects hold the most fds, the most first: their lines joined by
    /// `;`, `none` without one.
    fn top_object_fds_holders(&self) -> String {
        let mut held = client_fds::survey(&self.display);
        held.sort_by_key(|(_, objects)| std::cmp::Reverse(objects.fds()));
        let lines: Vec<String> = held
            .into_iter()
            .take(TOP_OBJECT_HOLDERS)
            .map(|(client, objects)| objects.line(&client, &self.display).to_string())
            .collect();
        if lines.is_empty() {
            "none".to_owned()
        } else {
            lines.join(";")
        }
    }
}

/// A client holding fds of kokeWM's, as the shed weighs it.
struct FdHolder {
    client: ClientId,
    /// Its live dmabufs' plane fds and its objects'.
    fds: u64,
    objects: ObjectFds,
}

/// Follows a sample of kokeWM's fds on `display` (the runtime's idle maintenance; the
/// fixture's): [`State::fds_sampled`], then a dispatch of each client it ended, which cleans
/// that client up at once (judgment-log 145, C6-3). A dispatch of all clients reaches a client
/// only on an event of its own: until then an ended client that sends nothing keeps its
/// buffers and fds, and the next shed could pick it again.
pub(crate) fn follow_sample(display: &mut Display<State>, state: &mut State, sample: FdSample) {
    for client in state.fds_sampled(sample) {
        // The client is killed: its dispatch fails, and cleans it up.
        let _ = display.backend().dispatch_single_client(state, client);
    }
}

#[cfg(test)]
mod tests;
