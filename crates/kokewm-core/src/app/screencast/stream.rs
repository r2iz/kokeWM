// SPDX-License-Identifier: GPL-3.0-or-later
//! The casts' view of their streams (m3-plan P5): what a cast asks of its stream, and where
//! the streams come from. kokeWM's are koke-pipewire's, on the connection to the PipeWire
//! the app was given; the L2 tests' are the testkit's fakes.

use std::os::fd::OwnedFd;

use koke_pipewire::{
    BufferAllocator, BufferId, ClientConfig, FrameMeta, PipeWire, PipeWireRemote, StreamError,
    StreamEvent, StreamOffer, VideoStream,
};

/// A video stream a cast feeds.
pub(crate) trait CastStream {
    /// What happened since the last call (the buffers the consumer gave back included).
    fn events(&mut self) -> Vec<StreamEvent>;

    /// Whether the free buffer `id` may be drawn into now: not while the consumer reads it, which
    /// it may begin to after it was told to be free. It is told so again once it is.
    fn claim(&mut self, id: BufferId) -> bool;

    /// Hands the free buffer `id`, drawn into, to the consumer: the frame's sequence number.
    fn queue(&mut self, id: BufferId, meta: &FrameMeta) -> Result<u64, StreamError>;

    /// Takes back the frames queued that the consumer has not got yet: it never sees them, and
    /// their buffers are free, or the stream ends (the next [`Self::events`] tell so).
    fn take_back(&mut self);

    /// Lets the buffers the consumer is done with come back (after a frame found none).
    fn recycle(&mut self);

    /// Has the consumer take new buffers in place of all it has, those it kept too, or the stream
    /// ends (the next [`Self::events`] tell so).
    fn make_buffers_again(&mut self);

    /// Offers `offer` from now on (the source's size changed).
    fn set_offer(&mut self, offer: StreamOffer) -> Result<(), StreamError>;

    /// Offers the formats again (after a device loss: the buffers are made again), or the
    /// stream ends (the next [`Self::events`] tell so).
    fn renegotiate(&mut self);
}

impl CastStream for VideoStream {
    fn events(&mut self) -> Vec<StreamEvent> {
        VideoStream::events(self)
    }

    fn claim(&mut self, id: BufferId) -> bool {
        VideoStream::claim(self, id)
    }

    fn queue(&mut self, id: BufferId, meta: &FrameMeta) -> Result<u64, StreamError> {
        VideoStream::queue(self, id, meta)
    }

    fn take_back(&mut self) {
        VideoStream::take_back(self);
    }

    fn recycle(&mut self) {
        VideoStream::recycle(self);
    }

    fn make_buffers_again(&mut self) {
        VideoStream::make_buffers_again(self);
    }

    fn set_offer(&mut self, offer: StreamOffer) -> Result<(), StreamError> {
        VideoStream::set_offer(self, offer)
    }

    fn renegotiate(&mut self) {
        VideoStream::renegotiate(self);
    }
}

/// Where the casts' streams come from.
pub(crate) trait CastStreams {
    /// A stream named `name` offering `offer`, its buffers made by `allocator`.
    fn open(
        &mut self,
        name: &str,
        offer: StreamOffer,
        allocator: Box<dyn BufferAllocator>,
    ) -> Result<Box<dyn CastStream>, StreamError>;

    /// Runs what the connection has to do now. An error: it broke, and every stream with
    /// it.
    fn dispatch(&mut self) -> Result<(), StreamError>;

    /// The descriptor the main loop is to watch for [`Self::dispatch`], once, after a new
    /// connection was made.
    fn take_watch(&mut self) -> Option<OwnedFd>;
}

/// kokeWM's PipeWire: connected at the first cast, again after it broke.
pub(crate) struct PipeWireStreams {
    remote: PipeWireRemote,
    config: ClientConfig,
    connection: Option<PipeWire>,
    /// The new connection's descriptor is not watched yet.
    unwatched: bool,
}

impl PipeWireStreams {
    /// The streams of the daemon at `remote`, as a client reading `config`.
    pub(crate) fn new(remote: PipeWireRemote, config: ClientConfig) -> Self {
        Self {
            remote,
            config,
            connection: None,
            unwatched: false,
        }
    }

    fn connection(&mut self) -> Result<&PipeWire, StreamError> {
        if self.connection.is_none() {
            let connection = PipeWire::connect(&self.remote, &self.config)?;
            tracing::info!(remote = %self.remote.path().display(), "connected to PipeWire");
            self.connection = Some(connection);
            self.unwatched = true;
        }
        Ok(self.connection.as_ref().expect("connected just now"))
    }
}

impl CastStreams for PipeWireStreams {
    fn open(
        &mut self,
        name: &str,
        offer: StreamOffer,
        allocator: Box<dyn BufferAllocator>,
    ) -> Result<Box<dyn CastStream>, StreamError> {
        let stream = self.connection()?.video_stream(name, offer, allocator)?;
        Ok(Box::new(stream))
    }

    fn dispatch(&mut self) -> Result<(), StreamError> {
        let Some(connection) = &self.connection else {
            return Ok(());
        };
        let dispatched = connection.dispatch();
        if dispatched.is_err() {
            self.connection = None;
        }
        dispatched
    }

    fn take_watch(&mut self) -> Option<OwnedFd> {
        if !std::mem::take(&mut self.unwatched) {
            return None;
        }
        let fd = self.connection.as_ref()?.fd().try_clone_to_owned();
        fd.map_err(|e| tracing::warn!(%e, "PipeWire's descriptor cannot be watched"))
            .ok()
    }
}
