// SPDX-License-Identifier: GPL-3.0-or-later
//! The process `agent open` leaves behind. It holds one connection to kokeWM, and with it the
//! grants, and carries out what later kokectl processes send to its socket, one at a time in
//! the order received. A wait holds up none of the others: it is answered when it is over.
//! Closing the handle overtakes everything: it cuts the connection at once.
//!
//! The broker ends, and its socket goes, when the handle is closed, when no grant is left or
//! when kokeWM's connection ends. It never asks for a grant again that ended.

use std::collections::VecDeque;
use std::fs::Permissions;
use std::io::{BufReader, ErrorKind, Read as _, Write as _};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, ensure};
use base64::prelude::{BASE64_STANDARD, Engine as _};
use koke_ipc::{LineCodec, Value};

use super::connection::{CallError, Connection, MAX_REPLY, MAX_REQUEST, object, read_message};
use super::endpoint::Endpoint;
use super::private_dir::PrivateDir;
use crate::now;

/// How often the broker looks at its grants, and how often while a command waits for them.
const POLL: Duration = Duration::from_millis(500);
const WAITING_POLL: Duration = Duration::from_millis(100);
/// How long a request that kokeWM is too busy for is tried again.
const BUSY_LIMIT: Duration = Duration::from_secs(60);
/// How long a client may take to write its one line.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
/// How long kokeWM may take for an observation.
const OBSERVE_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a window may have to be quiet, in milliseconds, as kokeWM limits it.
const QUIET: std::ops::RangeInclusive<u64> = 200..=5_000;
/// How many commands may be queued, and how many may wait.
const QUEUE: usize = 32;
const MAX_PICTURE: usize = 16 << 20;
/// A drag's moves between its ends, and the time between them.
const DRAG_STEPS: u32 = 10;
const DRAG_PACE: Duration = Duration::from_millis(16);

/// One grant to ask for: its access, and the whole request.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Wanted {
    pub(crate) access: &'static str,
    pub(crate) request: Value,
}

/// A command and where its answer goes.
struct Job {
    request: Value,
    client: UnixStream,
}

/// A client's wait. kokeWM keeps one at a time on a connection and cannot be told to drop it,
/// so the broker only asks it for the revision now, and decides for each wait itself.
struct Waiter {
    client: UnixStream,
    until: Instant,
    event: Event,
}

/// What a wait is for.
enum Event {
    /// Every grant asked for is active.
    Active,
    /// The revision is past this one.
    Change(u64),
    /// The revision stays the same for `still`: the one last seen, and since when.
    Quiet {
        still: Duration,
        seen: Option<(u64, Instant)>,
    },
}

impl Event {
    /// The reply to a wait for it, if that is over now that the view has `revision` (`None`:
    /// the grant to see it ended).
    fn over(&mut self, revision: Option<u64>, now: Instant) -> Option<Value> {
        let Some(revision) = revision else {
            return Some(ended("ended"));
        };
        let reason = match self {
            Self::Active => return None,
            Self::Change(since) => (revision > *since).then_some("changed"),
            Self::Quiet { still, seen } => match seen {
                Some((last, from)) if *last == revision => {
                    (now.saturating_duration_since(*from) >= *still).then_some("quiet")
                }
                _ => {
                    *seen = Some((revision, now));
                    None
                }
            },
        };
        let mut reply = ended(reason?);
        reply["revision"] = revision.into();
        Some(reply)
    }
}

/// What a command is answered with: a line, then a picture's bytes if there is one.
struct Answer {
    line: Value,
    picture: Vec<u8>,
}

impl From<Value> for Answer {
    fn from(line: Value) -> Self {
        Self {
            line,
            picture: Vec::new(),
        }
    }
}

/// Connects to `endpoint`, asks for the first of `wanted`, and tells `ready` the handle once
/// commands can come; then serves them until the end. The connection is made here, so that
/// the process kokeWM shows to the user is this one.
pub(crate) fn run(
    endpoint: &Endpoint,
    wanted: Vec<Wanted>,
    ready: impl FnOnce(&str) -> anyhow::Result<()>,
) -> Result<(), Failure> {
    let stream = endpoint.connect().map_err(Failure::Unreachable)?;
    let connection =
        Connection::open(stream, endpoint.environment()).map_err(|e| Failure::Refused(e.into()))?;
    let mut grants = Grants::new(connection, wanted);
    grants.ask_next().map_err(|e| Failure::Refused(e.into()))?;
    let (socket, commands) = Socket::listen(&grants.connection).map_err(Failure::Refused)?;
    ready(&socket.handle).map_err(Failure::Refused)?;
    grants.serve(&commands);
    Ok(())
}

/// Why there is no broker.
pub(crate) enum Failure {
    Unreachable(anyhow::Error),
    Refused(anyhow::Error),
}

/// The directory of the brokers' sockets.
pub(super) fn directory() -> anyhow::Result<std::path::PathBuf> {
    let runtime = std::env::var_os(koke_ipc::address::RUNTIME_DIR_ENV)
        .map(std::path::PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .context("XDG_RUNTIME_DIR is not set to an absolute path")?;
    Ok(runtime.join("kokewm-agents"))
}

pub(super) fn file_name(handle: &str) -> String {
    format!("{handle}.sock")
}

/// The broker's socket, removed when dropped.
struct Socket {
    handle: String,
    dir: Arc<PrivateDir>,
}

impl Socket {
    fn listen(connection: &Connection) -> anyhow::Result<(Self, Receiver<Job>)> {
        let dir = Arc::new(PrivateDir::create(&directory()?)?);
        let mut random = [0; 16];
        std::fs::File::open("/dev/urandom")?.read_exact(&mut random)?;
        let handle = format!("{:032x}", u128::from_ne_bytes(random));
        let path = dir.entry(&file_name(&handle));
        let listener = UnixListener::bind(&path).context("cannot make the handle's socket")?;
        let socket = Self { handle, dir };
        std::fs::set_permissions(&path, Permissions::from_mode(0o600))?;
        let (sender, commands) = sync_channel(QUEUE);
        let kokewm = connection.stream()?;
        let closed = socket.dir.clone();
        thread::Builder::new().spawn(move || {
            for client in listener.incoming().flatten() {
                let (sender, kokewm, dir, path) = (
                    sender.clone(),
                    kokewm.try_clone(),
                    closed.clone(),
                    path.clone(),
                );
                // A client that takes its time holds up no other.
                let _ = thread::Builder::new().spawn(move || {
                    let close = || {
                        let _ = std::fs::remove_file(&path);
                        if let Ok(kokewm) = &kokewm {
                            let _ = kokewm.shutdown(Shutdown::Both);
                        }
                    };
                    receive(client, &sender, close);
                    drop(dir);
                });
            }
        })?;
        Ok((socket, commands))
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.dir.entry(&file_name(&self.handle)));
    }
}

/// Takes the one command of `client`: queues it, or calls `close` if it closes the handle.
fn receive(client: UnixStream, queue: &SyncSender<Job>, close: impl FnOnce()) {
    let Ok(request) = accept(&client) else {
        return;
    };
    if request["op"] == "close" {
        close();
        answer(client, &done().into());
        return;
    }
    if let Err(full) = queue.try_send(Job { request, client }) {
        use std::sync::mpsc::TrySendError::{Disconnected, Full};
        let (Full(job) | Disconnected(job)) = full;
        answer(
            job.client,
            &refused("busy", "too many commands wait").into(),
        );
    }
}

/// The command `client` sent, if it is this user's.
fn accept(client: &UnixStream) -> anyhow::Result<Value> {
    let peer = rustix::net::sockopt::socket_peercred(client)?;
    ensure!(
        admits(peer.uid, rustix::process::geteuid()),
        "another user's process"
    );
    client.set_read_timeout(Some(REQUEST_TIMEOUT))?;
    client.set_write_timeout(Some(crate::TIMEOUT))?;
    read_message(&mut BufReader::new(client), MAX_REQUEST)?.context("no command")
}

fn admits(peer: rustix::process::Uid, own: rustix::process::Uid) -> bool {
    peer == own
}

fn answer(mut client: UnixStream, answer: &Answer) {
    // A client that went, or does not read, only loses its own answer.
    if let Ok(line) = LineCodec::new(MAX_REPLY - 1).encode(&answer.line) {
        let _ = client
            .write_all(&line)
            .and_then(|()| client.write_all(&answer.picture));
    }
}

fn done() -> Value {
    object([("ok", true.into())])
}

fn refused(code: &str, message: &str) -> Value {
    object([
        ("ok", false.into()),
        ("code", code.into()),
        ("error", message.into()),
    ])
}

/// Whether `client` has gone, and so expects nothing to happen anymore.
fn gone(client: &UnixStream) -> bool {
    let mut stream = client;
    let gone = client.set_nonblocking(true).is_err()
        || match stream.read(&mut [0]) {
            Ok(_) => true,
            Err(e) => e.kind() != ErrorKind::WouldBlock,
        };
    gone || client.set_nonblocking(false).is_err()
}

/// A refusal's code and message.
type Refusal = (String, String);

/// The connection and the grants it holds.
struct Grants {
    connection: Connection,
    /// What was not asked for yet. The next is asked for once all before it are active: the
    /// user sees one request at a time, and a denial ends the rest.
    wanted: VecDeque<Wanted>,
    asked: Vec<&'static str>,
    /// The grants that have not ended, as kokeWM last told them.
    live: Vec<Value>,
    /// Why not everything wanted can be active anymore.
    failed: Option<Refusal>,
    busy_since: Option<Instant>,
    /// The revision of the last observation, from which a wait for a change starts.
    observed: Option<u64>,
    waiters: Vec<Waiter>,
}

impl Grants {
    fn new(connection: Connection, wanted: Vec<Wanted>) -> Self {
        Self {
            connection,
            wanted: wanted.into(),
            asked: Vec::new(),
            live: Vec::new(),
            failed: None,
            busy_since: None,
            observed: None,
            waiters: Vec::new(),
        }
    }

    fn serve(mut self, commands: &Receiver<Job>) {
        let mut due = now();
        loop {
            if now() >= due {
                if self.refresh().is_err() || self.settle_waiters().is_err() || self.ended() {
                    return;
                }
                let pause = if self.waiters.is_empty() {
                    POLL
                } else {
                    WAITING_POLL
                };
                due = now() + pause;
            }
            let job = match commands.recv_timeout(due.saturating_duration_since(now())) {
                Ok(job) if gone(&job.client) => continue,
                Ok(job) => job,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let done = if job.request["op"] == "wait" {
                match self.event(&job.request) {
                    Ok(event) => {
                        self.waiters.push(Waiter {
                            client: job.client,
                            until: now() + wait_time(&job.request),
                            event,
                        });
                        due = now();
                        continue;
                    }
                    Err(e) => Err(e),
                }
            } else {
                self.carry_out(job.request)
            };
            match done {
                Ok(done) => answer(job.client, &done),
                Err(CallError::Refused { code, message }) => {
                    answer(job.client, &refused(&code, &message).into());
                }
                Err(CallError::Lost(e)) => {
                    let message = format!("{e:#}; whether the command took effect is unknown");
                    answer(job.client, &refused("connection_lost", &message).into());
                    return;
                }
            }
        }
    }

    /// Answers the waits that are over, and forgets those whose client went. An error is the
    /// end of the connection.
    fn settle_waiters(&mut self) -> anyhow::Result<()> {
        self.waiters.retain(|waiter| !gone(&waiter.client));
        let watched = |waiter: &Waiter| !matches!(waiter.event, Event::Active);
        let revision = if self.waiters.iter().any(watched) {
            self.revision()?
        } else {
            None
        };
        let consent = match &self.failed {
            Some((code, message)) => Some(refused(code, message)),
            None if self.wanted.is_empty() && self.all_asked_are_active() => Some(done()),
            None => None,
        };
        let now = now();
        for mut waiter in std::mem::take(&mut self.waiters) {
            let (over, late) = if watched(&waiter) {
                (waiter.event.over(revision, now), ended("timeout"))
            } else {
                let late = refused("timeout", "not every grant is active");
                (consent.clone(), late)
            };
            match over.or_else(|| (now >= waiter.until).then_some(late)) {
                Some(line) => answer(waiter.client, &line.into()),
                None => self.waiters.push(waiter),
            }
        }
        Ok(())
    }

    /// The revision of what may be seen now, or `None` without an active grant to see it. A
    /// wait without time tells it at once.
    fn revision(&mut self) -> anyhow::Result<Option<u64>> {
        let told = self.epoch("screen").and_then(|epoch| {
            let request = object([
                ("op", "wait".into()),
                ("for", "change".into()),
                ("epoch", epoch),
                ("since", 0.into()),
                ("timeout_ms", 0.into()),
            ]);
            self.connection.call(request, crate::TIMEOUT)
        });
        match told {
            Ok(told) => Ok(told["revision"].as_u64()),
            Err(CallError::Refused { .. }) => Ok(None),
            Err(CallError::Lost(e)) => Err(e),
        }
    }

    fn ended(&self) -> bool {
        self.live.is_empty() && self.wanted.is_empty()
    }

    fn state(&self, access: &str) -> Option<&Value> {
        self.live.iter().find(|g| g["access"] == access)
    }

    fn all_asked_are_active(&self) -> bool {
        self.asked
            .iter()
            .all(|access| self.state(access).is_some_and(|g| g["state"] == "active"))
    }

    fn ask_next(&mut self) -> Result<(), CallError> {
        if let Some(next) = self.wanted.front() {
            self.connection.call(next.request.clone(), crate::TIMEOUT)?;
            self.asked.push(next.access);
            self.wanted.pop_front();
        }
        Ok(())
    }

    fn fail(&mut self, code: String, message: String) {
        self.wanted.clear();
        self.failed.get_or_insert((code, message));
    }

    /// Learns the grants' states, and asks for the next one if it is its turn. An error is
    /// the end of the connection.
    fn refresh(&mut self) -> anyhow::Result<Value> {
        let status = object([("op", "status".into())]);
        let mut status = match self.connection.call(status, crate::TIMEOUT) {
            Ok(status) => status,
            Err(CallError::Lost(e)) => return Err(e),
            // A locked kokeWM tells nothing, and has ended every grant.
            Err(CallError::Refused { code, message }) => {
                self.live.clear();
                self.fail(code, message);
                return Ok(Value::Null);
            }
        };
        self.live = status["grants"].as_array().cloned().unwrap_or_default();
        self.live.retain(|g| g["state"] != "ended");
        if let Some(access) = self.asked.iter().find(|a| self.state(a).is_none()) {
            let why = format!("the {access} grant was denied, taken back, returned or expired");
            self.fail("inactive_grant".into(), why);
        } else if self.all_asked_are_active() {
            self.ask_in_turn()?;
        }
        // The epochs are of use on this connection only.
        for grant in status["grants"].as_array_mut().into_iter().flatten() {
            if let Some(grant) = grant.as_object_mut() {
                grant.remove("epoch");
            }
        }
        Ok(status)
    }

    fn ask_in_turn(&mut self) -> anyhow::Result<()> {
        match self.ask_next() {
            Ok(()) => self.busy_since = None,
            Err(CallError::Refused { code, .. })
                if code == "busy"
                    && self.busy_since.get_or_insert_with(now).elapsed() < BUSY_LIMIT => {}
            Err(CallError::Lost(e)) => return Err(e),
            Err(CallError::Refused { code, message }) => self.fail(code, message),
        }
        Ok(())
    }

    /// The epoch of the active grant for `access`.
    fn epoch(&mut self, access: &str) -> Result<Value, CallError> {
        let active = |grants: &Self| {
            let grant = grants.state(access).filter(|g| g["state"] == "active")?;
            Some(grant["epoch"].clone()).filter(Value::is_u64)
        };
        if let Some(epoch) = active(self) {
            return Ok(epoch);
        }
        self.refresh()?;
        active(self).ok_or_else(|| {
            let message = format!("there is no active {access} grant");
            CallError::refused("access_not_granted", &message)
        })
    }

    fn carry_out(&mut self, mut request: Value) -> Result<Answer, CallError> {
        match request["op"].as_str() {
            Some("status") => Ok(self.refresh()?.into()),
            Some("observe") => self.observe(),
            Some("click" | "move" | "scroll_at" | "chord" | "text") => {
                request["epoch"] = self.epoch("input")?;
                self.connection.call(request, crate::TIMEOUT)?;
                Ok(done().into())
            }
            Some("drag") => {
                let epoch = self.epoch("input")?;
                self.drag(&request, &epoch)?;
                Ok(done().into())
            }
            _ => Err(CallError::refused("unsupported", "unknown command")),
        }
    }

    /// What the client's wait `request` is for.
    fn event(&mut self, request: &Value) -> Result<Event, CallError> {
        let invalid = |message| CallError::refused("invalid_request", message);
        if self.waiters.len() >= QUEUE {
            return Err(CallError::refused("busy", "too many commands wait"));
        }
        if request["for"] == "active" {
            return Ok(Event::Active);
        }
        self.epoch("screen")?;
        if request["for"] == "change" {
            let since = request["since"].as_u64().or(self.observed);
            return since
                .map(Event::Change)
                .ok_or_else(|| invalid("observe first, or give a revision to wait from"));
        }
        let still = request["quiet_ms"]
            .as_u64()
            .filter(|ms| request["for"] == "quiet" && QUIET.contains(ms))
            .ok_or_else(|| invalid("a window is quiet for 200 to 5000 ms"))?;
        Ok(Event::Quiet {
            still: Duration::from_millis(still),
            seen: None,
        })
    }

    fn observe(&mut self) -> Result<Answer, CallError> {
        let epoch = self.epoch("screen")?;
        let request = object([("op", "observe".into()), ("epoch", epoch.clone())]);
        let seen = self.connection.call(request, OBSERVE_TIMEOUT)?;
        let picture = self.picture(&epoch, &seen)?;
        self.observed = seen["revision"].as_u64();
        Ok(Answer {
            line: seen,
            picture,
        })
    }

    /// The picture of the observation `seen`, read piece by piece. Nothing else of this
    /// connection comes between, which would replace it.
    fn picture(&mut self, epoch: &Value, seen: &Value) -> Result<Vec<u8>, CallError> {
        let size = seen["image"]["bytes"]
            .as_u64()
            .and_then(|size| usize::try_from(size).ok())
            .filter(|size| (1..=MAX_PICTURE).contains(size) && seen["image"]["format"] == "png")
            .context("kokeWM told of a picture kokectl cannot take")?;
        let mut picture = Vec::with_capacity(size);
        while picture.len() < size {
            let request = object([
                ("op", "image_read".into()),
                ("epoch", epoch.clone()),
                ("observation", seen["observation"].clone()),
                ("offset", picture.len().into()),
            ]);
            let piece = self.connection.call(request, crate::TIMEOUT)?;
            let data = piece["data"]
                .as_str()
                .and_then(|data| BASE64_STANDARD.decode(data).ok())
                .filter(|data| !data.is_empty() && data.len() <= size - picture.len())
                .context("kokeWM sent a piece that does not fit the picture")?;
            picture.extend(data);
        }
        Ok(picture)
    }

    /// Presses at the start and releases at the end. If it fails in between, input is given
    /// back instead: that takes the button from the application without a drop where the
    /// pointer happens to be.
    fn drag(&mut self, request: &Value, epoch: &Value) -> Result<(), CallError> {
        let ends = ["x", "y", "to_x", "to_y"].map(|name| request[name].as_f64());
        let [Some(x), Some(y), Some(to_x), Some(to_y)] = ends else {
            return Err(CallError::refused("invalid_request", "a drag has two ends"));
        };
        let act = |op: &str| object([("op", op.into()), ("epoch", epoch.clone())]);
        let to = |step: u32| {
            let part = f64::from(step) / f64::from(DRAG_STEPS);
            let mut to = act("move");
            to["x"] = (x + (to_x - x) * part).into();
            to["y"] = (y + (to_y - y) * part).into();
            if !request["observation"].is_null() {
                to["observation"] = request["observation"].clone();
            }
            to
        };
        let button = |pressed: bool| {
            let mut button = act("button");
            button["button"] = request["button"].clone();
            button["pressed"] = pressed.into();
            button
        };
        self.connection.call(to(0), crate::TIMEOUT)?;
        self.connection.call(button(true), crate::TIMEOUT)?;
        let mut dropped = Ok(());
        for step in 1..=DRAG_STEPS {
            thread::sleep(DRAG_PACE);
            dropped = self.connection.call(to(step), crate::TIMEOUT).map(drop);
            if dropped.is_err() {
                break;
            }
        }
        dropped = dropped.and_then(|()| {
            self.connection
                .call(button(false), crate::TIMEOUT)
                .map(drop)
        });
        if let Err(CallError::Refused { code, message }) = dropped {
            // Refused only if the grant has ended already, which has the same effect.
            if let Err(lost @ CallError::Lost(_)) =
                self.connection.call(act("release"), crate::TIMEOUT)
            {
                return Err(lost);
            }
            return Err(CallError::Refused {
                code,
                message: format!("{message}; the drag was given up and input is not held anymore"),
            });
        }
        dropped
    }
}

/// The reply to a wait that is over for this reason.
fn ended(reason: &str) -> Value {
    object([("ok", true.into()), ("reason", reason.into())])
}

fn wait_time(request: &Value) -> Duration {
    Duration::from_millis(request["timeout_ms"].as_u64().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use rustix::process::Uid;

    use super::admits;

    #[test]
    fn only_the_brokers_own_user_is_admitted() {
        let user = Uid::from_raw(1000);
        assert!(admits(user, user));
        assert!(!admits(Uid::ROOT, user));
        assert!(!admits(Uid::from_raw(1001), user));
    }
}
