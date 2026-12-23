// SPDX-License-Identifier: GPL-3.0-or-later
//! Each agent's authority lives only as long as its dedicated socket connection.

#[cfg(test)]
pub(super) mod tests;

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{ErrorKind, IoSlice, Read, Write};
use std::mem::MaybeUninit;
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use calloop::generic::Generic;
use calloop::ping::{Ping, make_ping};
use calloop::timer::{TimeoutAction, Timer};
use calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken};
use koke_ipc::LineCodec;
use rustix::event::{PollFd, PollFlags, Timespec};
use rustix::io::retry_on_intr;
use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, sendmsg};
use serde_json::Value;

use super::deferred::AppData;
use super::ipc::{self, IpcSetupError};

const MAX_PEERS: usize = 16;
/// The longest line each way, its newline included.
pub(super) const REQUEST_LIMIT: usize = 16 * 1024;
pub(super) const REPLY_LIMIT: usize = 64 * 1024;
const COMMANDS_PER_WAKE: usize = 16;
const TICK: Duration = Duration::from_millis(200);

/// What a command is answered with: a line, and the file descriptor that goes with it, if any.
#[derive(Debug)]
pub(super) struct AgentReply {
    pub(super) body: Value,
    /// The client gets a copy with the first byte of the line. `body` has to tell of it.
    pub(super) fd: Option<OwnedFd>,
}

impl From<Value> for AgentReply {
    fn from(body: Value) -> Self {
        Self { body, fd: None }
    }
}

pub(super) trait Endpoint {
    fn connect(&mut self, pid: u32) -> Option<u64>;
    /// The reply, or `None` if it comes later through [`Self::replies`].
    fn command(&mut self, peer: u64, request: Value) -> Option<AgentReply>;
    fn disconnect(&mut self, peer: u64);
    /// Whether notices still need ticking even if the last peer has gone.
    fn tick(&mut self) -> bool;
    /// `wake` is to be pinged whenever [`Self::replies`] has some.
    fn wake_with(&mut self, wake: Ping);
    fn replies(&mut self) -> Vec<(u64, Value)>;
}

impl<D: AppData> Endpoint for D {
    fn connect(&mut self, pid: u32) -> Option<u64> {
        self.state_mut().agent_connect(pid)
    }

    fn command(&mut self, peer: u64, request: Value) -> Option<AgentReply> {
        self.state_mut().agent_command(peer, request)
    }

    fn disconnect(&mut self, peer: u64) {
        self.state_mut().agent_disconnect(peer);
    }

    fn tick(&mut self) -> bool {
        let state = self.state_mut();
        state.agent_tick();
        state.agent_controls()
    }

    fn wake_with(&mut self, wake: Ping) {
        self.state_mut().agent_wake_with(wake);
    }

    fn replies(&mut self) -> Vec<(u64, Value)> {
        self.state_mut().agent_replies()
    }
}

#[derive(Debug, Default)]
struct Peers {
    sources: HashMap<u64, Connected>,
    timer: Option<RegistrationToken>,
    wake: Option<RegistrationToken>,
}

#[derive(Debug)]
struct Connected {
    token: RegistrationToken,
    stream: Rc<PeerStream>,
}

/// A connection that ends for its client when it ends here, even while whoever accepted it
/// still holds a copy of the fd ([`AgentServer::adopt`]).
#[derive(Debug)]
struct PeerStream(UnixStream);

impl AsFd for PeerStream {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

impl Drop for PeerStream {
    fn drop(&mut self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

#[derive(Debug)]
pub(super) struct AgentServer {
    /// None if connections only come through [`AgentServer::adopt`].
    listener: Option<RegistrationToken>,
    peers: Rc<RefCell<Peers>>,
}

impl AgentServer {
    /// A server nobody can find: whoever holds a connection hands it to [`Self::adopt`],
    /// until [`Self::open`].
    pub(super) fn private() -> Self {
        Self {
            listener: None,
            peers: Rc::default(),
        }
    }

    /// Takes the connections to a socket beside the IPC's from now on.
    pub(super) fn open<D: Endpoint + 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
        ipc_path: &Path,
    ) -> Result<(), IpcSetupError> {
        self.stop_listening(handle);
        let socket = ipc::bind(&ipc_path.with_added_extension("agent"))?;
        let connections = self.peers.clone();
        let weak = handle.downgrade();
        let listener = handle
            .insert_source(
                Generic::new(socket, Interest::READ, Mode::Edge),
                move |_, socket, data| {
                    let Some(handle) = weak.upgrade() else {
                        return Ok(PostAction::Remove);
                    };
                    for _ in 0..MAX_PEERS {
                        match socket.accept() {
                            Ok(stream) => admit(stream, &handle, &connections, data),
                            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                                return Ok(PostAction::Continue);
                            }
                            Err(e)
                                if matches!(
                                    e.kind(),
                                    ErrorKind::Interrupted | ErrorKind::ConnectionAborted
                                ) => {}
                            Err(e) => {
                                tracing::warn!(%e, "cannot accept an agent connection");
                                return Ok(PostAction::Continue);
                            }
                        }
                    }
                    Ok(PostAction::Reregister)
                },
            )
            .map_err(|e| IpcSetupError::EventLoop(e.error))?;
        self.listener = Some(listener);
        Ok(())
    }

    /// Takes no more connections by itself; those it has go on.
    pub(super) fn stop_listening<D>(&mut self, handle: &LoopHandle<'static, D>) {
        if let Some(listener) = self.listener.take() {
            handle.remove(listener);
        }
    }

    /// Ends every connection. The endpoint is not told: it let go of them itself. Its notices
    /// still get their ticks.
    pub(super) fn hang_up<D>(&self, handle: &LoopHandle<'static, D>) {
        let mut peers = self.peers.borrow_mut();
        for (_, connected) in peers.sources.drain() {
            handle.remove(connected.token);
        }
        if let Some(wake) = peers.wake.take() {
            handle.remove(wake);
        }
    }

    /// Takes a connection accepted elsewhere, with the checks of one accepted here.
    pub(super) fn adopt<D: Endpoint + 'static>(
        &self,
        handle: &LoopHandle<'static, D>,
        stream: UnixStream,
        data: &mut D,
    ) {
        admit(stream, handle, &self.peers, data);
    }

    /// Remove all registrations when the compositor exits.
    pub(super) fn close<D>(mut self, handle: &LoopHandle<'static, D>) {
        self.stop_listening(handle);
        self.hang_up(handle);
        if let Some(timer) = self.peers.borrow_mut().timer.take() {
            handle.remove(timer);
        }
    }
}

fn ensure_timer<D: Endpoint + 'static>(
    handle: &LoopHandle<'static, D>,
    peers: &Rc<RefCell<Peers>>,
) -> Result<(), calloop::Error> {
    if peers.borrow().timer.is_some() {
        return Ok(());
    }
    let ticking = peers.clone();
    let timer = handle
        .insert_source(Timer::from_duration(TICK), move |_, _, data| {
            if data.tick() || !ticking.borrow().sources.is_empty() {
                TimeoutAction::ToDuration(TICK)
            } else {
                ticking.borrow_mut().timer = None;
                TimeoutAction::Drop
            }
        })
        .map_err(|e| e.error)?;
    peers.borrow_mut().timer = Some(timer);
    Ok(())
}

/// Lets the endpoint wake the loop for replies that follow their command later.
fn ensure_wake<D: Endpoint + 'static>(
    handle: &LoopHandle<'static, D>,
    peers: &Rc<RefCell<Peers>>,
    data: &mut D,
) -> std::io::Result<()> {
    if peers.borrow().wake.is_some() {
        return Ok(());
    }
    let (wake, source) = make_ping()?;
    let connected = peers.clone();
    let token = handle
        .insert_source(source, move |(), _, data| {
            send_later(&connected.borrow().sources, data.replies());
        })
        .map_err(|e| std::io::Error::other(e.error))?;
    peers.borrow_mut().wake = Some(token);
    data.wake_with(wake);
    Ok(())
}

/// A client that cannot take its reply loses the connection, as in [`exchange`]; the
/// shutdown wakes its source, which ends its grants.
fn send_later(sources: &HashMap<u64, Connected>, replies: Vec<(u64, Value)>) {
    for (peer, reply) in replies {
        if let Some(Connected { stream, .. }) = sources.get(&peer)
            && send(&stream.0, &reply.into()).is_none()
        {
            let _ = stream.0.shutdown(Shutdown::Both);
        }
    }
}

fn send(mut stream: &UnixStream, reply: &AgentReply) -> Option<()> {
    let line = LineCodec::new(REPLY_LIMIT - 1).encode(&reply.body).ok()?;
    let sent = match &reply.fd {
        None => 0,
        Some(fd) => send_with(stream, &line, fd.as_fd())?,
    };
    stream.write_all(&line[sent..]).ok()
}

/// Sends `fd` with the start of `line`: how much of that went, which is some.
fn send_with(stream: &UnixStream, line: &[u8], fd: BorrowedFd<'_>) -> Option<usize> {
    let fds = [fd];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut ancillary = SendAncillaryBuffer::new(&mut space);
    if !ancillary.push(SendAncillaryMessage::ScmRights(&fds)) {
        return None;
    }
    let line = [IoSlice::new(line)];
    retry_on_intr(|| sendmsg(stream, &line, &mut ancillary, SendFlags::NOSIGNAL))
        .ok()
        .filter(|&sent| sent > 0)
}

fn admit<D: Endpoint + 'static>(
    stream: UnixStream,
    handle: &LoopHandle<'static, D>,
    peers: &Rc<RefCell<Peers>>,
    data: &mut D,
) {
    let stream = PeerStream(stream);
    if peers.borrow().sources.len() >= MAX_PEERS {
        return;
    }
    let Ok(cred) = rustix::net::sockopt::socket_peercred(&stream.0) else {
        return;
    };
    if cred.uid != rustix::process::getuid() || stream.0.set_nonblocking(true).is_err() {
        return;
    }
    if let Err(e) = ensure_timer(handle, peers) {
        tracing::warn!(%e, "cannot start agent expiry timer");
        return;
    }
    if let Err(e) = ensure_wake(handle, peers, data) {
        tracing::warn!(%e, "cannot send agent replies later");
        return;
    }
    let Some(peer) = data.connect(cred.pid.as_raw_pid() as u32) else {
        return;
    };
    let connected = peers.clone();
    let mut lines = LineCodec::new(REQUEST_LIMIT - 1);
    let stream = Rc::new(stream);
    let source = handle.insert_source(
        Generic::new(stream.clone(), Interest::BOTH, Mode::Edge),
        move |_, stream, data| {
            if let Some(action) =
                exchange(&stream.0, &mut lines, |request| data.command(peer, request))
            {
                return Ok(action);
            }
            let _ = stream.0.shutdown(Shutdown::Both);
            connected.borrow_mut().sources.remove(&peer);
            data.disconnect(peer);
            Ok(PostAction::Remove)
        },
    );
    match source {
        Ok(token) => {
            let connected = Connected { token, stream };
            peers.borrow_mut().sources.insert(peer, connected);
        }
        Err(e) => {
            data.disconnect(peer);
            tracing::warn!(error = %e.error, "cannot watch an agent connection");
        }
    }
}

/// Stop on EOF even when requests remain in the kernel or the decoder. A client that
/// cannot take a reply immediately loses the connection instead of queuing more input.
fn exchange(
    mut stream: &UnixStream,
    lines: &mut LineCodec,
    mut command: impl FnMut(Value) -> Option<AgentReply>,
) -> Option<PostAction> {
    let mut remaining = COMMANDS_PER_WAKE;
    let mut budget = REQUEST_LIMIT;
    let mut buf = [0; 4096];
    loop {
        while remaining > 0 {
            let Some(request) = lines.next_value().ok()? else {
                break;
            };
            let mut poll = [PollFd::new(stream, PollFlags::RDHUP)];
            if rustix::event::poll(&mut poll, Some(&Timespec::default())).ok()? != 0 {
                return None;
            }
            if let Some(reply) = command(request) {
                send(stream, &reply)?;
            }
            remaining -= 1;
        }
        if remaining == 0 || budget == 0 {
            // An edge on writability wakes buffered lines even when no unread bytes remain.
            return Some(PostAction::Reregister);
        }
        let room = budget.min(buf.len());
        match stream.read(&mut buf[..room]) {
            Ok(0) => return None,
            Ok(n) => {
                budget -= n;
                lines.push(&buf[..n]);
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Some(PostAction::Continue),
            Err(_) => return None,
        }
    }
}
