// SPDX-License-Identifier: GPL-3.0-or-later
//! Damage history of a persistent scene buffer and of the buffers it is encoded into.
//!
//! Buffer age has the same meaning as in Smithay's `OutputDamageTracker`:
//! age 0 means the buffer's contents are unknown, so it is repaired in full.
//! A buffer of age `k >= 1` holds the frame presented `k` frames ago, so it is
//! repaired with the current damage plus the damage of the previous `k - 1`
//! frames. If the history does not reach back to that frame, the repair is full.
//!
//! History only advances for frames that were actually drawn: a scene frame
//! that is begun but never committed leaves the scene buffer's contents
//! unknown, so the next scene frame is full.

mod repair;
mod ring;
mod scene;

pub use repair::{Repair, scanout_encode_damage};
pub use ring::DamageRing;
pub use scene::{FrameTicket, SceneContents, SceneHistory};
