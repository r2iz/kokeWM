// SPDX-License-Identifier: GPL-3.0-or-later
//! The times of the frames: when an output renders and when that frame is expected to be
//! seen, when the frame callbacks of its clients are answered and when the event loop must
//! wake, as pure state machines (M2 plan 4.5), and how the one simulation clock moves
//! (ADR-006).
//!
//! Every clock is a [`FrameClock`]: the app hands it each [`ClockEvent`] with the time and
//! carries out the [`ClockActions`] it returns, logging their [`Diagnostic`]s; a render
//! carries its target presentation time, which is what the frame samples. The
//! [`VblankClock`] paces a KMS output on its flips, at its mode's refresh or, while VRR is
//! applied, at a [`VariableRefresh`] (which may let a cursor-only update wait for the
//! content), the [`HostFrameClock`] the nested backend's window on the host's frame
//! callbacks, and the [`FallbackTimer`] what no output's frames answer. [`callback_due`]
//! says when a surface is due its next frame callback. The [`SimClock`] steps the
//! simulation to the targets and the times of changes, and jumps a long gap or the first
//! after a wake ([`SimAdvance`]).
//!
//! The [`RenderEstimate`] says how long an output's frames take to render, by the
//! [`CostClass`] of their cost, from the frames before; the output's [`StartPlan`] says,
//! from it and the clock's target, when a render starts and the target it is drawn for
//! (ADR-006 decision 9).
#![warn(missing_docs)]

use std::time::Duration;

mod clock;
mod estimate;
mod fallback;
mod host;
mod lfc;
mod sim;
mod stability;
mod start;
mod target;
mod vblank;
mod vrr_limiter;

pub use clock::{
    BufferlessCommit, ClockActions, ClockEvent, Diagnostic, FrameClock, PresentOutcome,
};
pub use estimate::{
    COLD_BELOW, CostClass, Cut, ESTIMATE_MARGIN, ESTIMATE_WINDOW, FrameSample, GpuSample, IDLE_CUT,
    NoEstimate, PathKinds, RenderEstimate, UNTRUSTED_RUN,
};
pub use fallback::{FALLBACK_INTERVAL, FallbackTimer, callback_due};
pub use host::HostFrameClock;
pub use lfc::{
    DEFAULT_ACTIVE_WINDOW, DEFAULT_ENTER_HYSTERESIS_FRAMES, DEFAULT_EXIT_MARGIN_MHZ,
    DEFAULT_MAX_REPEATS_PER_FRAME, LfcCancelReason, LfcConfig, LfcController, LfcCounters,
    LfcDiagnostic, LfcEvidence, LfcReason,
};
pub use sim::{MAX_SIM_ADVANCE, SimAdvance, SimClock};
pub use stability::{
    DEFAULT_BOUNDARY_BAND_MHZ, DEFAULT_ENTER_UNSTABLE_FRAMES, DEFAULT_EXIT_STABLE_FRAMES,
    DEFAULT_MAX_SLEW, DEFAULT_MIN_DWELL, DEFAULT_SWING_THRESHOLD, FlickerPolicyMode,
    StabilityConfig, StabilityController, StabilityReason, StabilityStatus,
};
pub use start::{
    Early, Generation, GenerationChange, Grid, HEADROOM, NowReason, PlanEvent, Planned, Replan,
    Start, StartFacts, StartPlan, draw_order,
};
pub use vblank::{FlipAlarm, FlipLimits, VariableRefresh, VblankClock};
pub use vrr_limiter::{
    DEFAULT_HEADROOM_MHZ, DEFAULT_HYSTERESIS, DeadlineErrorSummary, LimiterDecision,
    LimiterInactiveReason, VrrLimiter, VrrLimiterConfig, VrrRangeHz,
};

/// The delay before retrying after the first of consecutive failed presents.
const FIRST_RETRY: Duration = Duration::from_millis(16);
