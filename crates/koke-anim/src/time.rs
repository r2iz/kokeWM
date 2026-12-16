// SPDX-License-Identifier: GPL-3.0-or-later
use koke_time::MonoTime;

/// Seconds from `start` to `t`; zero when `t` is before `start`.
pub(crate) fn seconds_since(start: MonoTime, t: MonoTime) -> f64 {
    t.saturating_duration_since(start).as_secs_f64()
}
