// SPDX-License-Identifier: GPL-3.0-or-later
//! An agent's own session (`--agent-session`): its agents' connections come over one socket
//! inherited as standard input, from the `kokectl agent session` that started this kokeWM.
//!
//! Only the parent of a kokeWM can make it such a session: there is no variable, setting,
//! request or path that does, so a kokeWM that runs already cannot become one. The session
//! ends when the channel closes, that is, at the latest when that parent is gone.

use std::fs::OpenOptions;
use std::io::{self, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::rc::Rc;

use calloop::generic::Generic;
use calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken};
use rustix::io::Errno;
use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SocketType, recvmsg,
    sockopt,
};

use crate::app::agent_transport::AgentServer;
use crate::app::deferred::AppData;
use crate::app::ipc::IpcSetupError;

/// The connected `SOCK_SEQPACKET` socket the connections are handed over on, one to a
/// message.
#[derive(Debug)]
pub(crate) struct AgentChannel(OwnedFd);

/// What one message of the channel brought.
#[derive(Debug)]
enum Handed {
    Connection(UnixStream),
    /// A message without a connection, or none after all.
    Nothing,
    Closed,
}

impl AgentChannel {
    /// Takes the channel from standard input, which is empty from then on, so that no process
    /// started later inherits it.
    pub(crate) fn take_stdin() -> io::Result<Self> {
        let channel = Self::from_socket(io::stdin().as_fd())?;
        let null = OpenOptions::new().read(true).open("/dev/null")?;
        rustix::stdio::dup2_stdin(null)?;
        Ok(channel)
    }

    fn from_socket(socket: impl AsFd) -> io::Result<Self> {
        let socket = socket.as_fd();
        if sockopt::socket_domain(socket)? != AddressFamily::UNIX
            || sockopt::socket_type(socket)? != SocketType::SEQPACKET
            || sockopt::socket_peercred(socket)?.uid != rustix::process::getuid()
        {
            return Err(io::Error::other("it is not this user's socket pair"));
        }
        // Closed in the processes started later.
        Ok(Self(socket.try_clone_to_owned()?))
    }

    fn receive_from(channel: impl AsFd) -> io::Result<Handed> {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let mut byte = [0];
        let received = match recvmsg(
            channel,
            &mut [IoSliceMut::new(&mut byte)],
            &mut control,
            RecvFlags::CMSG_CLOEXEC | RecvFlags::DONTWAIT,
        ) {
            Err(Errno::AGAIN | Errno::INTR) => return Ok(Handed::Nothing),
            received => received?,
        };
        let connection = control.drain().find_map(|message| match message {
            RecvAncillaryMessage::ScmRights(mut fds) => fds.next(),
            _ => None,
        });
        Ok(match connection {
            Some(fd) => Handed::Connection(fd.into()),
            None if received.bytes == 0 => Handed::Closed,
            None => Handed::Nothing,
        })
    }
}

/// The agents of an agent's own session, served until it closes.
#[derive(Debug)]
pub(super) struct AgentSession {
    server: Rc<AgentServer>,
    channel: RegistrationToken,
}

impl AgentSession {
    /// Serves the connections `channel` brings; `end` is called once, when it closes.
    pub(super) fn open<D: AppData + 'static>(
        handle: &LoopHandle<'static, D>,
        channel: AgentChannel,
        end: fn(&mut D),
    ) -> Result<Self, IpcSetupError> {
        let server = Rc::new(AgentServer::private());
        let adopting = Rc::clone(&server);
        let weak = handle.downgrade();
        let channel = handle
            .insert_source(
                Generic::new(channel.0, Interest::READ, Mode::Level),
                move |_, fd, data| {
                    let Some(handle) = weak.upgrade() else {
                        return Ok(PostAction::Remove);
                    };
                    match AgentChannel::receive_from(fd) {
                        Ok(Handed::Connection(stream)) => adopting.adopt(&handle, stream, data),
                        Ok(Handed::Nothing) => {}
                        Ok(Handed::Closed) => {
                            tracing::info!("the agent session's owner is gone; ending");
                            end(data);
                            // The close removes it: its slot must stay its own until then.
                            return Ok(PostAction::Disable);
                        }
                        Err(e) => {
                            tracing::error!(%e, "the agent session's channel failed; ending");
                            end(data);
                            return Ok(PostAction::Disable);
                        }
                    }
                    Ok(PostAction::Continue)
                },
            )
            .map_err(|e| IpcSetupError::EventLoop(e.error))?;
        Ok(Self { server, channel })
    }

    /// Ends the connections and removes every source.
    pub(super) fn close<D>(self, handle: &LoopHandle<'static, D>) {
        // With its callback, the other holder of the server.
        handle.remove(self.channel);
        if let Some(server) = Rc::into_inner(self.server) {
            server.close(handle);
        }
    }
}

#[cfg(test)]
mod tests;
