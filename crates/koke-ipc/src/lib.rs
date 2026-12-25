// SPDX-License-Identifier: GPL-3.0-or-later
//! The IPC contract between kokectl and kokeWM (m2-plan 3.38, 4.9): where kokeWM listens
//! ([`address`]), the [`Request`]s it takes and the [`Response`]s it gives, the documented
//! payloads of its successful answers ([`reply`]), and the JSON lines that carry them
//! ([`LineCodec`]). A client that subscribes gets a stream of [`event`]s instead (m6-plan
//! 4.7): kokeWM sends it through [`Subscribers`], a [`SubscriberQueue`] each, and the client
//! reads it back with [`EventStream`].
//!
//! A client connects to the Unix socket, writes one request per line and reads one response
//! line per request, in order:
//!
//! ```
//! use koke_ipc::{LineCodec, Request, Response, reply};
//!
//! let codec = LineCodec::default();
//! let line = codec.encode(&Request::Version).unwrap();
//! assert_eq!(line, b"{\"request\":\"version\"}\n");
//!
//! // kokeWM's side.
//! let mut server = LineCodec::default();
//! server.push(&line);
//! assert_eq!(server.next_value::<Request>().unwrap(), Some(Request::Version));
//! let version = reply::Version { compositor: "0.1.0".into(), protocol: koke_ipc::PROTOCOL_VERSION };
//! let answer = codec.encode(&Response::ok(&version)).unwrap();
//!
//! // The client's side.
//! let mut client = LineCodec::default();
//! client.push(&answer);
//! let Some(Response::Ok(payload)) = client.next_value::<Response>().unwrap() else { panic!() };
//! assert_eq!(reply::decode::<reply::Version>(payload).unwrap(), version);
//! ```
#![warn(missing_docs)]

pub mod address;
mod codec;
pub mod event;
mod event_stream;
pub mod reply;
mod request;
mod response;
mod subscriber_queue;
mod subscribers;
mod window;

pub use codec::{IpcError, LineCodec, MAX_LINE};
pub use event_stream::{EventStream, Received, SNAPSHOT_RECEIVE_MAX, StreamError};
pub use request::{
    FlickerMitigationMode, OutputSelector, OutputTestChange, Request, TextPage, VrrMode,
};
pub use response::{ErrorCode, Response, Value};
pub use subscriber_queue::{QueueLimits, SubscriberQueue};
pub use subscribers::{SubscribeError, SubscriberLimits, Subscribers};
pub use window::{StateChange, WindowSelector, WindowState};

/// The version of this contract. kokeWM reports it in [`reply::Version`]; it changes when a
/// request or a payload changes incompatibly.
pub const PROTOCOL_VERSION: u32 = 1;
