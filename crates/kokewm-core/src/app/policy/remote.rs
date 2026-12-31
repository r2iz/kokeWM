// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy in another process (m2-plan 4.3, 4.7; the C# policy host), as a
//! [`PolicyPort`]: the contract's messages framed on one connection (`koke_policy::wire`)
//! and the session's bookkeeping (`koke_policy::session::Arbiter`).
//!
//! - The host speaks first: it has [`RemoteLimits::handshake`] (5 s) from the connection
//!   to say `Hello`, which is answered with `Welcome` and the whole world.
//! - What the host is sent is what the version the handshake chose has
//!   (`koke_policy::tier`).
//! - The world: before each request and event, the host is sent the world when it differs
//!   (but for its serial) from the last one it was sent, so that it decides on the world as
//!   it is (events alone do not carry the stack, the focus or the keyboard's owner). Version
//!   1 sends the whole world (the pointer in it); version 2 sends what changed
//!   (`koke_policy::delta::diff`; the pointer goes with the requests and events that need it,
//!   so that it moving alone sends nothing), and the whole world again when the host asks
//!   with `Resync`. The host keeps the latest world it was sent. One that asks after it was sent
//!   changes may have lost them and answered from the world before ([`Decision::Resynced`]).
//! - Version 2's answers carry the commands the host decided along with them; an answer
//!   kokeWM drops (late, say) is told of ([`Decision::Dropped`]).
//! - What the host decides counts from when it was read: [`PolicyPort::poll`] never gives
//!   out what was read after the time it is given. An answer read after its request's
//!   deadline is dropped.
//! - A host that misses three deadlines in a row, does not answer three pings in a row
//!   (one every [`RemoteLimits::ping`]), breaks the order of the session, or leaves more
//!   than [`RemoteLimits::unread`] bytes unread is cut: the connection is shut down, its
//!   process is ended and started again by its supervisor, and the new one gets the whole
//!   world when it says `Hello`.
//!
//! A port only carries: while it does not answer (no host connected, or one that has not
//! said `Hello`), the requests are answered in its stead (`Failover`).

mod channel;
#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::collections::VecDeque;
use std::io;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use koke_policy::contract::{Event, FromPolicy, RequestKind, ToPolicy, World};
use koke_policy::delta;
use koke_policy::session::{Arbiter, Issued, Link, SessionError, UNRESPONSIVE_AFTER};
use koke_policy::tier;
use koke_time::MonoTime;

use super::{Answered, Decision, PolicyPort, RequestId, budget};
use crate::app::services::ProcessEnd;
use crate::app::supervisor::ExitKind;
use channel::{Channel, ChannelError};

/// The variable that names the descriptor of the policy host's connection (the C# host
/// reads it, then clears it).
pub(crate) const POLICY_FD_ENV: &str = "KOKE_POLICY_FD";

/// The policy host's exit code that asks to be started again (EX_TEMPFAIL): it outgrew its
/// memory limit, or generations it let go stay held (ADR-023 decision 11).
pub(crate) const HOST_EXIT_RESTART: i32 = 75;

/// What the policy host's exit means to its supervisor (m3-plan 4.5, ADR-020's addendum of
/// M3's H4): 0 is clean only when kokeWM had asked the host to end (closing its connection,
/// a restart, kokeWM's exit); a 0 it chose itself is the policy's own `Environment.Exit(0)`,
/// a failure. [`HOST_EXIT_RESTART`] asks to be started again; anything else failed.
pub(crate) fn host_exit(end: ProcessEnd) -> ExitKind {
    match end.status {
        Some(0) if end.asked => ExitKind::Clean,
        Some(HOST_EXIT_RESTART) => ExitKind::RestartWanted,
        _ => ExitKind::Failed,
    }
}

/// The times and the cap a connection to a policy host lives by.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct RemoteLimits {
    /// From the connection to the host's `Hello`.
    pub(crate) handshake: Duration,
    /// Between pings; a ping not answered by the next one is missed.
    pub(crate) ping: Duration,
    /// The bytes that may wait for the host to read them.
    pub(crate) unread: usize,
}

impl Default for RemoteLimits {
    /// 5 s, 1 s (m2-plan 14.3) and 4 MiB (four worlds at the frame cap).
    fn default() -> Self {
        Self {
            handshake: Duration::from_secs(5),
            ping: Duration::from_secs(1),
            unread: 4 << 20,
        }
    }
}

/// Identifies one connection to a policy host; a new connection gets a new id.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ConnectionId(pub(crate) u64);

/// Why a connection is not taken.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RemoteError {
    /// Another connection holds the session.
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error("cannot use the policy's connection: {0}")]
    Io(#[from] io::Error),
}

/// A policy in another process: see the module documentation.
pub(crate) struct Remote {
    arbiter: Arbiter,
    limits: RemoteLimits,
    connection: Option<Connection>,
    /// The id of the latest connection.
    connections: u64,
    /// What the host decided, with when it was read, in order.
    received: VecDeque<(MonoTime, Decision)>,
    /// A host of a version without images declared one (warned of once).
    warned_image: bool,
    /// Whether a shader of a session below version 4 was warned of.
    warned_shader: bool,
}

/// The connection to the host.
struct Connection {
    id: ConnectionId,
    channel: Channel,
    /// When `Hello` is due, until it came.
    hello_by: Option<MonoTime>,
    ping: Ping,
    /// The world the host was sent last, as its version has it.
    sent_world: Option<World>,
    /// Whether it was sent changes since the last whole world.
    sent_changes: bool,
}

/// What the host sent, read from its connection ([`Remote::hear`]) and not taken yet
/// ([`Remote::take_heard`]).
pub(crate) struct Heard {
    messages: Vec<FromPolicy>,
    /// How the read ended, after the messages.
    status: Result<(), ChannelError>,
}

impl Heard {
    /// Whether the host is sent the whole world for a message among it.
    pub(crate) fn wants_the_world(&self) -> bool {
        self.messages
            .iter()
            .any(|msg| matches!(msg, FromPolicy::Hello(_) | FromPolicy::Resync))
    }
}

/// The pings of a connection.
#[derive(Debug)]
struct Ping {
    /// When the next ping goes out (once the host said `Hello`).
    next_at: Option<MonoTime>,
    /// The nonce of the latest ping.
    nonce: u64,
    /// The latest ping has not been answered.
    awaited: bool,
    /// Pings missed in a row.
    missed: u32,
}

impl Remote {
    /// No host connected yet.
    pub(crate) fn new(limits: RemoteLimits) -> Self {
        Self {
            arbiter: Arbiter::new(),
            limits,
            connection: None,
            connections: 0,
            received: VecDeque::new(),
            warned_image: false,
            warned_shader: false,
        }
    }

    /// The version of the contract the connected host speaks, once it said `Hello` (and until
    /// it disconnects or stops answering).
    pub(crate) fn version(&self) -> Option<u32> {
        if self.arbiter.link() == Link::Ready {
            self.arbiter.version()
        } else {
            None
        }
    }

    /// A host connected over `stream` at `now`: it has the session unless another one has.
    pub(crate) fn connect(
        &mut self,
        stream: UnixStream,
        now: MonoTime,
    ) -> Result<ConnectionId, RemoteError> {
        if self.connection.is_some() {
            return Err(SessionError::Busy.into());
        }
        let channel = Channel::new(stream, self.limits.unread)?;
        self.arbiter.connect()?;
        self.connections += 1;
        let id = ConnectionId(self.connections);
        self.connection = Some(Connection {
            id,
            channel,
            hello_by: now.checked_add(self.limits.handshake),
            ping: Ping {
                next_at: None,
                nonce: 0,
                awaited: false,
                missed: 0,
            },
            sent_world: None,
            sent_changes: false,
        });
        tracing::info!(connection = id.0, "a policy host connected");
        Ok(id)
    }

    /// The connection `id` can be read at `now`: takes what the host sent (`world` is what
    /// it is sent after its `Hello`). Returns whether the connection is still open.
    #[cfg(test)]
    pub(crate) fn readable(&mut self, id: ConnectionId, world: &World, now: MonoTime) -> bool {
        self.hear(id)
            .is_some_and(|heard| self.take_heard(id, heard, Some(world), now))
    }

    /// The connection `id` can be read: what the host sent, for [`Self::take_heard`]; `None`
    /// if it is not the open one.
    pub(crate) fn hear(&mut self, id: ConnectionId) -> Option<Heard> {
        let connection = self.open(id)?;
        let mut messages = Vec::new();
        let status = connection.channel.receive(&mut messages);
        Some(Heard { messages, status })
    }

    /// Takes what the host sent over the connection `id` ([`Self::hear`]) at `now`, with the
    /// `world` it is sent if it [wants it](Heard::wants_the_world). Returns whether the
    /// connection is still open.
    pub(crate) fn take_heard(
        &mut self,
        id: ConnectionId,
        heard: Heard,
        world: Option<&World>,
        now: MonoTime,
    ) -> bool {
        let Heard { messages, status } = heard;
        for msg in messages {
            if let Err(why) = self.take(msg, world, now) {
                self.cut(&why);
                return false;
            }
        }
        match status {
            Ok(()) => true,
            Err(ChannelError::Closed) => {
                tracing::info!(connection = id.0, "the policy host closed its connection");
                self.end();
                false
            }
            Err(e) => {
                self.cut(&e);
                false
            }
        }
    }

    /// The connection `id` can be written: sends what waits. Returns whether the connection
    /// is still open.
    pub(crate) fn writable(&mut self, id: ConnectionId) -> bool {
        let Some(connection) = self.open(id) else {
            return false;
        };
        match connection.channel.flush() {
            Ok(()) => true,
            Err(e) => {
                self.cut(&e);
                false
            }
        }
    }

    /// The open connection, if a host is connected (until it closes its connection, kokeWM
    /// cuts it, or its process exits).
    pub(crate) fn connection(&self) -> Option<ConnectionId> {
        self.connection.as_ref().map(|c| c.id)
    }

    /// Closes the connection `id` (its process exited).
    pub(crate) fn close(&mut self, id: ConnectionId) {
        if self.open(id).is_some() {
            tracing::info!(connection = id.0, "the policy host's process exited");
            self.end();
        }
    }

    /// The connection `id`, if it is the open one.
    fn open(&mut self, id: ConnectionId) -> Option<&mut Connection> {
        self.connection.as_mut().filter(|c| c.id == id)
    }

    /// Takes one message the host sent, read at `now`; `world` is there for one that
    /// [wants it](Heard::wants_the_world).
    fn take(&mut self, msg: FromPolicy, world: Option<&World>, now: MonoTime) -> Result<(), Cut> {
        let Some(connection) = &mut self.connection else {
            return Ok(());
        };
        match msg {
            FromPolicy::Hello(hello) => {
                let world = world.expect("a hello is sent the world");
                let [welcome, _] = self.arbiter.hello(&hello, world.clone())?;
                let version = self.arbiter.version().unwrap_or(1);
                tracing::info!(
                    host = hello.host_name,
                    version,
                    "the policy host said hello"
                );
                connection.hello_by = None;
                connection.ping.next_at = now.checked_add(self.limits.ping);
                connection.channel.send(welcome)?;
                connection.sent_world = None;
                send_whole_world(connection, world, version)?;
                self.received
                    .push_back((now, Decision::Welcomed { version }));
            }
            // A version 1 host sends the commands it decided along with an answer as its own,
            // before it (ADR-018); version 2's go in the answer (ADR-022 decision 20).
            FromPolicy::Answer(answer) => {
                let seq = answer.seq;
                let version = self.arbiter.version().unwrap_or(1);
                match self.arbiter.answer(answer, now)? {
                    Some(answer) => self.received.push_back((
                        now,
                        Decision::Reply {
                            id: RequestId(answer.seq),
                            reply: answer.reply,
                            along: answer.along,
                            host: Some(Answered { seq, version }),
                        },
                    )),
                    None => {
                        tracing::debug!(seq, "dropping a late answer of the policy");
                        self.received.push_back((now, Decision::Dropped { seq }));
                    }
                }
                if self.arbiter.link() == Link::Unresponsive {
                    return Err(Cut::Unresponsive);
                }
            }
            FromPolicy::Pong { nonce } => {
                if self.arbiter.link() != Link::Ready {
                    return Err(SessionError::OutOfOrder("a pong").into());
                }
                if connection.ping.awaited && nonce == connection.ping.nonce {
                    connection.ping.awaited = false;
                    connection.ping.missed = 0;
                }
            }
            FromPolicy::Commands(commands) => {
                if self.arbiter.link() != Link::Ready {
                    return Err(SessionError::OutOfOrder("commands").into());
                }
                let version = self.arbiter.version().unwrap_or(1);
                self.received
                    .push_back((now, Decision::Commands { commands, version }));
            }
            FromPolicy::Resync => {
                let version = self.arbiter.version().unwrap_or(1);
                if self.arbiter.link() != Link::Ready {
                    return Err(SessionError::OutOfOrder("a resync").into());
                }
                if version < 2 {
                    tracing::debug!("the policy asked for Resync, which version 1 does not have");
                    return Ok(());
                }
                tracing::debug!("the policy asked for the whole world");
                let world = world.expect("a resync is sent the world");
                let lost = connection.sent_changes;
                send_whole_world(connection, world, version)?;
                if lost {
                    self.received.push_back((now, Decision::Resynced));
                }
            }
            message @ FromPolicy::DeclareShader(_) => {
                if self.arbiter.link() != Link::Ready {
                    return Err(SessionError::OutOfOrder("a shader").into());
                }
                // Version 4's (m7-stage4-freeze 2): dropped in a session of a lower version,
                // which goes on (warned once).
                let version = self.arbiter.version().unwrap_or(1);
                let needs = message.version();
                if let FromPolicy::DeclareShader(shader) = message
                    && version >= needs
                {
                    self.received.push_back((now, Decision::Shader(shader)));
                } else if !std::mem::replace(&mut self.warned_shader, true) {
                    tracing::warn!(
                        needs,
                        chosen = version,
                        "dropping a shader the policy declared: the session's version has \
                         none (warned once)"
                    );
                }
            }
            message @ FromPolicy::DeclareImage(_) => {
                if self.arbiter.link() != Link::Ready {
                    return Err(SessionError::OutOfOrder("an image").into());
                }
                // Version 3's (m6-stage3-freeze 0.3): dropped in a session of a lower version,
                // which goes on (warned once).
                let version = self.arbiter.version().unwrap_or(1);
                let needs = message.version();
                if let FromPolicy::DeclareImage(image) = message
                    && version >= needs
                {
                    self.received.push_back((now, Decision::Image(image)));
                } else if !std::mem::replace(&mut self.warned_image, true) {
                    tracing::warn!(
                        needs,
                        chosen = version,
                        "dropping an image the policy declared: the session's version has \
                         none (warned once)"
                    );
                }
            }
        }
        Ok(())
    }

    /// Sends `msg` as the session's version has it (nothing if it has no such message), to
    /// a host that answers, after `world` (as the version sends it) when the host has not
    /// been sent it (but for its serial); cuts the connection when it cannot. Returns whether
    /// the connection took `msg`: the host may not have read it yet.
    fn send_with(&mut self, world: &World, msg: ToPolicy) -> bool {
        if self.arbiter.link() != Link::Ready {
            return false;
        }
        let version = self.arbiter.version().unwrap_or(1);
        let Some(msg) = tier::outgoing(msg, version) else {
            return false;
        };
        let Some(connection) = &mut self.connection else {
            return false;
        };
        let sent = send_world(connection, world, version);
        match sent.and_then(|()| connection.channel.send(msg)) {
            Ok(()) => true,
            Err(e) => {
                self.cut(&e);
                false
            }
        }
    }

    /// What is due by `now`: the handshake's end, the deadlines, the pings.
    fn tick(&mut self, now: MonoTime) {
        if self.arbiter.link() == Link::Ready {
            let _missed = self.arbiter.expire(now);
            if self.arbiter.link() == Link::Unresponsive {
                return self.cut(&Cut::Unresponsive);
            }
        }
        let Some(connection) = &mut self.connection else {
            return;
        };
        if connection.hello_by.is_some_and(|by| by <= now) {
            return self.cut(&Cut::NoHello);
        }
        let ping = &mut connection.ping;
        if !ping.next_at.is_some_and(|at| at <= now) {
            return;
        }
        if ping.awaited {
            ping.missed += 1;
            if ping.missed >= UNRESPONSIVE_AFTER {
                return self.cut(&Cut::NoPong);
            }
        }
        ping.nonce += 1;
        ping.awaited = true;
        ping.next_at = now.checked_add(self.limits.ping);
        let nonce = ping.nonce;
        if let Err(e) = connection.channel.send(ToPolicy::Ping { nonce }) {
            self.cut(&e);
        }
    }

    /// Ends the connection for `why`: it is shut down, and the host is asked nothing more
    /// until another connects (what it decided before stays).
    fn cut(&mut self, why: &dyn std::fmt::Display) {
        if let Some(connection) = &self.connection {
            tracing::warn!(connection = connection.id.0, %why, "cutting the policy host");
        }
        self.end();
    }

    /// The connection is over.
    fn end(&mut self) {
        self.arbiter.disconnect();
        if let Some(connection) = self.connection.take() {
            connection.channel.shut_down();
        }
    }
}

/// Why a host is cut, besides its channel's errors.
#[derive(Debug, thiserror::Error)]
enum Cut {
    #[error("the policy host did not say hello in time")]
    NoHello,
    #[error("the policy host missed {UNRESPONSIVE_AFTER} deadlines in a row")]
    Unresponsive,
    #[error("the policy host answered none of {UNRESPONSIVE_AFTER} pings in a row")]
    NoPong,
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error(transparent)]
    Channel(#[from] ChannelError),
}

/// `world` as a session of `version` sees it.
fn world_of_version(world: &World, version: u32) -> World {
    match tier::outgoing(ToPolicy::FullState(world.clone()), version) {
        Some(ToPolicy::FullState(world)) => world,
        _ => unreachable!("every version has the whole world"),
    }
}

/// Sends the host the whole `world`, as its `version` sees it.
fn send_whole_world(
    connection: &mut Connection,
    world: &World,
    version: u32,
) -> Result<(), ChannelError> {
    let world = world_of_version(world, version);
    connection
        .channel
        .send(ToPolicy::FullState(world.clone()))?;
    connection.sent_world = Some(world);
    connection.sent_changes = false;
    Ok(())
}

/// Sends the host `world` (as its `version` sees it) if it differs from the one it holds but
/// for its serial: version 1 the whole world, version 2 what changed.
fn send_world(
    connection: &mut Connection,
    world: &World,
    version: u32,
) -> Result<(), ChannelError> {
    let Some(sent) = &connection.sent_world else {
        return send_whole_world(connection, world, version);
    };
    if holds_world(sent, world, version) {
        return Ok(());
    }
    let world = world_of_version(world, version);
    if version >= 2 {
        let change = delta::diff(sent, &world);
        connection.channel.send(ToPolicy::WorldDelta(change))?;
        connection.sent_changes = true;
    } else {
        connection
            .channel
            .send(ToPolicy::FullState(world.clone()))?;
    }
    connection.sent_world = Some(world);
    Ok(())
}

/// Whether a host that was sent `sent` (a world as its `version` has it) holds `world` but for
/// its serial. A world as any version has it is the whole one without its pointer and with its
/// windows as the version has them ([`world_of_version`]), so nothing is copied to compare
/// them.
fn holds_world(sent: &World, world: &World, version: u32) -> bool {
    let World {
        serial: _,
        outputs,
        windows,
        stack,
        window_focus,
        keyboard_owner_kind,
        pointer: _,
        groups,
    } = sent;
    *outputs == world.outputs
        && windows.len() == world.windows.len()
        && (windows.iter().zip(&world.windows))
            .all(|(sent, window)| tier::told_alike(sent, window, version))
        && *stack == world.stack
        && *window_focus == world.window_focus
        && *keyboard_owner_kind == world.keyboard_owner_kind
        && *groups == world.groups
}

impl PolicyPort for Remote {
    /// The request goes to a host that answers; its number is the session's either way.
    fn request(&mut self, kind: RequestKind, world: &World, now: MonoTime) -> RequestId {
        let budget = budget(&kind);
        match self.arbiter.request(kind, budget, now) {
            Issued::Send(request) => {
                let seq = request.seq;
                self.send_with(world, ToPolicy::Request(request));
                RequestId(seq)
            }
            Issued::Unanswered { seq } => RequestId(seq),
        }
    }

    /// The event goes to a host that answers (another gets the whole world later).
    fn notify(&mut self, ev: Event, world: &World) -> bool {
        self.send_with(world, ToPolicy::Event(ev))
    }

    fn poll(&mut self, now: MonoTime, out: &mut Vec<Decision>) {
        self.tick(now);
        while let Some((at, _)) = self.received.front()
            && *at <= now
        {
            let (_, decision) = self.received.pop_front().expect("a front decision");
            out.push(decision);
        }
    }

    /// The earliest of: what was read and not polled, a request's deadline, the end of the
    /// handshake, the next ping.
    fn next_deadline(&self) -> Option<MonoTime> {
        let connection = self.connection.as_ref();
        [
            self.received.front().map(|(at, _)| *at),
            self.arbiter.next_deadline(),
            connection.and_then(|c| c.hello_by),
            connection.and_then(|c| c.ping.next_at),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn answering(&self) -> bool {
        self.arbiter.link() == Link::Ready
    }

    /// The version the session chose has the request.
    fn takes(&self, kind: &RequestKind) -> bool {
        self.arbiter
            .version()
            .is_some_and(|version| kind.version() <= version)
    }
}
