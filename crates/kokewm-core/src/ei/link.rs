// SPDX-License-Identifier: GPL-3.0-or-later
//! One EI connection from its handshake to its end, whichever way the input goes.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use reis::eis;
use reis::eis::connection::DisconnectReason;
use reis::eis::handshake::ContextType;
use reis::handshake::{EisHandshakeResp, EisHandshaker};
use reis::request::{Connection, Device, DeviceCapability, EisRequest, EisRequestConverter};
use reis::{Interface as _, PendingRequestResult};
use rustix::io::Errno;

use super::relay::Relay;

/// The first serial of a connection.
const FIRST_SERIAL: u32 = 1;
/// How many requests a client may make without framing them: what the converter keeps for it.
const UNFRAMED: usize = 4096;
/// How many requests and flushes may go by while the client leaves what it was sent unread:
/// what is kept for it is of that order.
const UNSENT: usize = 32 * 1024;

/// Why a connection is over.
#[derive(Debug, thiserror::Error)]
pub(crate) enum EiGone {
    #[error("the client left")]
    Left,
    #[error("the socket failed: {0}")]
    Io(#[from] io::Error),
    #[error("the client broke the protocol: {0}")]
    Protocol(String),
    #[error("the client asked for the other direction of input")]
    Direction,
    #[error("the client sends more than is kept for it")]
    Flood,
    #[error("the client does not take in what it is sent")]
    Stalled,
}

impl EiGone {
    /// Why, as the client is told.
    fn reason(&self) -> DisconnectReason {
        match self {
            Self::Left => DisconnectReason::Disconnected,
            Self::Io(_) => DisconnectReason::Transport,
            Self::Protocol(_) => DisconnectReason::Protocol,
            Self::Direction => DisconnectReason::Mode,
            Self::Flood | Self::Stalled => DisconnectReason::Error,
        }
    }
}

/// What a read of the socket brought, in order.
pub(super) enum Step {
    /// The handshake is done.
    Up(Connection),
    Request(EisRequest),
    /// The client waits for the answer to all it sent before: [`Synced::answer`].
    Sync(Synced),
}

/// A client's wish to know when what it sent so far was done.
pub(super) struct Synced(eis::Callback);

impl Synced {
    pub(super) fn answer(self) {
        self.0.done(0);
    }
}

enum Phase {
    Handshake(EisHandshaker),
    Up(EisRequestConverter),
}

/// The server's end of a connection. The client is told, and its socket shut down, when it
/// is dropped.
pub(super) struct Link {
    context: eis::Context,
    relay: Relay,
    phase: Phase,
    /// The direction the client must ask for.
    direction: ContextType,
    unframed: usize,
    /// The requests and flushes since the client was last sent all there was.
    unsent: usize,
    /// Why it is over, if it is.
    over: Option<(DisconnectReason, String)>,
}

impl Link {
    /// A connection and the client's end of it.
    pub(super) fn open(direction: ContextType) -> io::Result<(Self, OwnedFd)> {
        let (relay, ours, theirs) = Relay::open()?;
        let context = eis::Context::new(ours)?;
        let phase = Phase::Handshake(EisHandshaker::new(&context, FIRST_SERIAL));
        let mut link = Self {
            context,
            relay,
            phase,
            direction,
            unframed: 0,
            unsent: 0,
            over: None,
        };
        // The server's version is out already: a client may wait for it before it says more.
        link.flush().map_err(io::Error::other)?;
        Ok((link, theirs.into()))
    }

    /// The connection, once the handshake is done.
    pub(super) fn connection(&self) -> Option<&Connection> {
        match &self.phase {
            Phase::Handshake(_) => None,
            Phase::Up(converter) => Some(converter.handle()),
        }
    }

    /// Takes a piece of what the client sent into `steps`, without waiting for more. What
    /// came before the end of the connection is there with the error.
    pub(super) fn read(&mut self, steps: &mut Vec<Step>) -> Result<(), EiGone> {
        let read = self.take_in(steps);
        self.ends_with(read)
    }

    fn take_in(&mut self, steps: &mut Vec<Step>) -> Result<(), EiGone> {
        if !self.relay.take_in()? {
            return Err(EiGone::Left);
        }
        self.context.read()?;
        while let Some(pending) = self.context.pending_request() {
            self.unsent += 1;
            match pending {
                PendingRequestResult::Request(request) => self.take(request, steps)?,
                PendingRequestResult::ParseError(e) => {
                    return Err(EiGone::Protocol(e.to_string()));
                }
                // A request to an object that was just destroyed crossed it on the way.
                PendingRequestResult::InvalidObject(id) => {
                    if let Some(connection) = self.connection() {
                        let serial = connection.last_serial();
                        connection.connection().invalid_object(serial, id);
                    }
                }
            }
        }
        Ok(())
    }

    fn take(&mut self, request: eis::Request, steps: &mut Vec<Step>) -> Result<(), EiGone> {
        // `reis` would answer before what came with it was done.
        if let (
            Phase::Up(_),
            eis::Request::Connection(_, eis::connection::Request::Sync { callback }),
        ) = (&self.phase, &request)
        {
            if callback.version() != 1 {
                return Err(EiGone::Protocol("no such version of ei_callback".into()));
            }
            steps.push(Step::Sync(Synced(callback.clone())));
            return Ok(());
        }
        // The seat is the only one: without it the client has nothing left, and `reis` tells
        // of its release no more than the client.
        if matches!(request, eis::Request::Seat(_, eis::seat::Request::Release)) {
            return Err(EiGone::Left);
        }
        let broke = |e: &dyn std::error::Error| EiGone::Protocol(e.to_string());
        match &mut self.phase {
            Phase::Handshake(handshaker) => {
                if let Some(done) = handshaker.handle_request(request).map_err(|e| broke(&e))? {
                    let connection = self.finish_handshake(done)?;
                    steps.push(Step::Up(connection));
                }
            }
            Phase::Up(converter) => {
                self.unframed += usize::from(waits_for_a_frame(&request));
                converter.handle_request(request).map_err(|e| broke(&e))?;
                while let Some(request) = converter.next_request() {
                    match request {
                        EisRequest::Disconnect => return Err(EiGone::Left),
                        EisRequest::Frame(_)
                        | EisRequest::Bind(_)
                        | EisRequest::Ready(_)
                        | EisRequest::RequestDevice(_)
                        | EisRequest::DeviceClosed(_)
                        | EisRequest::DeviceStartEmulating(_)
                        | EisRequest::DeviceStopEmulating(_) => {}
                        _ => self.unframed = self.unframed.saturating_sub(1),
                    }
                    steps.push(Step::Request(request));
                }
                if self.unframed > UNFRAMED {
                    return Err(EiGone::Flood);
                }
            }
        }
        Ok(())
    }

    fn finish_handshake(&mut self, done: EisHandshakeResp) -> Result<Connection, EiGone> {
        let direction = done.context_type;
        let converter = EisRequestConverter::new(&self.context, done, FIRST_SERIAL);
        let connection = converter.handle().clone();
        self.phase = Phase::Up(converter);
        if direction != self.direction {
            return Err(EiGone::Direction);
        }
        for needed in ["ei_seat", "ei_device"] {
            if !connection.has_interface(needed) {
                return Err(EiGone::Protocol(format!("it has no {needed}")));
            }
        }
        Ok(connection)
    }

    /// Sends the client what it was told; false while its socket is full (the rest is kept
    /// for the next call).
    pub(super) fn flush(&mut self) -> Result<bool, EiGone> {
        let sent = self.send_out();
        self.ends_with(sent)
    }

    /// Sends the client all it was told. One that does not take it is over: this is for what
    /// is not kept for it.
    pub(super) fn flush_all(&mut self) -> Result<(), EiGone> {
        let sent = self.send_out().and_then(|all| match all {
            true => Ok(()),
            false => Err(EiGone::Flood),
        });
        self.ends_with(sent)
    }

    fn send_out(&mut self) -> Result<bool, EiGone> {
        let failed = |e: Errno| EiGone::Io(e.into());
        loop {
            let handed_on = match self.context.flush() {
                Ok(()) => true,
                Err(Errno::AGAIN) => false,
                Err(e) => return Err(failed(e)),
            };
            if !self.relay.send_out().map_err(failed)? {
                self.unsent += 1;
                return if self.unsent > UNSENT {
                    Err(EiGone::Flood)
                } else {
                    Ok(false)
                };
            }
            if handed_on {
                self.unsent = 0;
                return Ok(true);
            }
        }
    }

    /// The new `device`, if a keyboard, was told its keymap (`keymap::SentKeymap::tell`).
    pub(super) fn keymap_told(&mut self, device: &Device) {
        if let Some(keyboard) = device.interface::<eis::Keyboard>() {
            self.relay.keymap_told(keyboard.as_object().id());
        }
    }

    /// `done`; the client hears why with the end of the connection, if that is it.
    fn ends_with<T>(&mut self, done: Result<T, EiGone>) -> Result<T, EiGone> {
        done.inspect_err(|why| self.over = Some((why.reason(), why.to_string())))
    }

    /// Whether the client may not have been sent all it was told.
    pub(super) fn is_behind(&self) -> bool {
        self.unsent > 0
    }
}

/// Whether the converter keeps `request` until its device's frame.
fn waits_for_a_frame(request: &eis::Request) -> bool {
    matches!(
        request,
        eis::Request::Keyboard(..)
            | eis::Request::Pointer(..)
            | eis::Request::PointerAbsolute(..)
            | eis::Request::Scroll(..)
            | eis::Request::Button(..)
            | eis::Request::Touchscreen(..)
            | eis::Request::Text(..)
    )
}

/// The interface through which a device has `capability`.
pub(super) fn interface(capability: DeviceCapability) -> &'static str {
    match capability {
        DeviceCapability::Pointer => "ei_pointer",
        DeviceCapability::PointerAbsolute => "ei_pointer_absolute",
        DeviceCapability::Keyboard => "ei_keyboard",
        DeviceCapability::Touch => "ei_touchscreen",
        DeviceCapability::Scroll => "ei_scroll",
        DeviceCapability::Button => "ei_button",
        DeviceCapability::Text => "ei_text",
    }
}

impl AsFd for Link {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.relay.as_fd()
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        if let Phase::Up(converter) = &self.phase {
            let connection = converter.handle();
            match &self.over {
                Some((reason, why)) => connection.disconnected(*reason, Some(why)),
                None => connection.disconnected(DisconnectReason::Disconnected, None),
            }
            let _ = self.relay.send_out();
        }
    }
}
