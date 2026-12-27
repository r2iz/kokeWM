// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy contract on a byte stream (m2-plan 4.3, W1): the session's messages
//! ([`ToPolicy`], [`FromPolicy`]) as the prost messages of
//! `proto/kokewm/policy/v1/policy.proto`, each in one frame (its length as a varint, then
//! its body of at most [`MAX_FRAME`] bytes).
//!
//! ```
//! use koke_policy::contract::ToPolicy;
//! use koke_policy::wire::{Decoder, Encoder};
//!
//! let frame = Encoder::default().encode(ToPolicy::Ping { nonce: 300 })?;
//! assert_eq!(frame, [0x05, 0x1A, 0x03, 0x08, 0xAC, 0x02]);
//!
//! let mut decoder = Decoder::default();
//! decoder.push(&frame[..2]);
//! assert_eq!(decoder.next_message::<ToPolicy>()?, None);
//! decoder.push(&frame[2..]);
//! assert_eq!(decoder.next_message()?, Some(ToPolicy::Ping { nonce: 300 }));
//! # Ok::<(), koke_policy::wire::WireError>(())
//! ```
//!
//! Only this module sees prost: the contract is converted at its border, field by field.

mod convert;
mod frame;
mod refusals;

pub use frame::{Decoder, Encoder, MAX_FRAME};

use crate::contract::{FromPolicy, ToPolicy};

/// The prost messages generated from `proto/kokewm/policy/v1/policy.proto` (committed;
/// `tests/generated.rs` regenerates and compares them).
#[allow(missing_docs, clippy::all)]
mod pb {
    include!("kokewm.policy.v1.rs");
}

/// Why bytes are not a message, or a message cannot be sent.
#[derive(Debug, thiserror::Error)]
pub enum WireError {
    /// A frame's body is over the cap (or its length prefix is too long to be under it).
    #[error("a frame is over the cap of {max} bytes")]
    TooLarge {
        /// The cap.
        max: usize,
    },
    /// A frame's body is no protobuf message of its type.
    #[error("a frame holds no valid message")]
    Malformed(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// A field the contract requires, or a oneof, is absent.
    #[error("{0} is absent")]
    Missing(&'static str),
    /// An enum field holds UNSPECIFIED or a value this side does not know.
    #[error("{field} holds {value}, no value of its enum")]
    BadEnum {
        /// The field.
        field: &'static str,
        /// What it holds.
        value: i32,
    },
}

/// A message that travels in one frame: [`ToPolicy`] or [`FromPolicy`].
pub trait WireMessage: sealed::Sealed {}

impl WireMessage for ToPolicy {}
impl WireMessage for FromPolicy {}

mod sealed {
    use super::{WireError, frame, pb};
    use crate::contract::{FromPolicy, ToPolicy};

    pub trait Sealed: Sized {
        /// `self` as one frame of a body at most `max` bytes long.
        fn encode_frame(self, max: usize) -> Result<Vec<u8>, WireError>;
        /// The message in a frame's `body`.
        fn decode_body(body: &[u8]) -> Result<Self, WireError>;
    }

    impl Sealed for ToPolicy {
        fn encode_frame(self, max: usize) -> Result<Vec<u8>, WireError> {
            frame::encode(&pb::ToPolicy::from(self), max)
        }

        fn decode_body(body: &[u8]) -> Result<Self, WireError> {
            frame::decode::<pb::ToPolicy>(body)?.try_into()
        }
    }

    impl Sealed for FromPolicy {
        fn encode_frame(self, max: usize) -> Result<Vec<u8>, WireError> {
            frame::encode(&pb::FromPolicy::from(self), max)
        }

        fn decode_body(body: &[u8]) -> Result<Self, WireError> {
            frame::decode::<pb::FromPolicy>(body)?.try_into()
        }
    }
}
