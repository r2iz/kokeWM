// SPDX-License-Identifier: GPL-3.0-or-later
//! Monotonic time and injectable clocks.
#![warn(missing_docs)]

mod clock;
mod mono_time;

pub use clock::{Clock, ManualClock};
pub use mono_time::MonoTime;
