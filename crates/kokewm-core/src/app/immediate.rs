// SPDX-License-Identifier: GPL-3.0-or-later
//! Immediate presentation of a fullscreen surface with a new buffer.

use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::Grid;
use smithay::backend::renderer::element::Id;
use smithay::reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface};

use super::content_rate::{buffer_generation, producer_interval};
use crate::config::VrrImmediatePolicy;
use crate::output::drm::AsyncFlipRequest;
use crate::protocols::tearing_control::{buffer_wants_async, wants_async};

/// An immediate flip can complete anywhere in the scan. Preserve the last known
/// vblank phase on fixed outputs. VRR uses the completion time for cursor pacing.
pub(super) fn completion(grid: Grid, accepted: bool, at: MonoTime) -> koke_timing::ClockEvent {
    if accepted && matches!(grid, Grid::Fixed { .. }) {
        koke_timing::ClockEvent::Poll
    } else {
        koke_timing::ClockEvent::Shown { at, refresh: None }
    }
}

/// Retain predictive rendering after a presenter veto or an ordinary fallback. The
/// next frame can still try async submission at the predicted start.
pub(super) fn predict_start(
    grid: Grid,
    previous: Option<crate::output::drm::QueuedFrame>,
    due: impl FnOnce() -> bool,
) -> bool {
    matches!(grid, Grid::Variable { .. })
        || previous.is_some_and(|frame| frame.armed_async && !frame.async_flip)
        || !due()
}

fn allows(
    grid: Grid,
    policy: VrrImmediatePolicy,
    cadence: impl FnOnce() -> Option<Duration>,
) -> Result<(), &'static str> {
    let Grid::Variable { shortest, .. } = grid else {
        return Ok(());
    };
    match policy {
        VrrImmediatePolicy::Always => Ok(()),
        VrrImmediatePolicy::Never => Err("vrr_never"),
        VrrImmediatePolicy::AboveCeiling => match cadence() {
            None | Some(Duration::ZERO) => Err("cadence_unknown"),
            Some(interval) if interval >= shortest => Err("below_or_at_ceiling"),
            Some(_) => Ok(()),
        },
    }
}

/// Last fullscreen source observed on one output. A change of source first establishes
/// a synchronous baseline, including when a covering subsurface replaces the root.
#[derive(Debug, Default)]
pub(super) struct Immediate {
    last: Option<(WlSurface, u64)>,
}

impl Immediate {
    /// A scheduling prediction only. The upcoming scene must still show this source.
    pub(super) fn due(
        &self,
        grid: Grid,
        policy: VrrImmediatePolicy,
        now: MonoTime,
        force: impl FnOnce(&WlSurface) -> bool,
    ) -> bool {
        self.last.as_ref().is_some_and(|(surface, generation)| {
            surface.is_alive()
                && buffer_generation(surface) != *generation
                && permitted(surface, grid, policy, now, force).is_ok()
        })
    }

    /// Consume each applied buffer update once, even on a skipped or failed draw.
    pub(super) fn observe(
        &mut self,
        source: Result<&WlSurface, &'static str>,
        grid: Grid,
        policy: VrrImmediatePolicy,
        now: MonoTime,
        force: impl FnOnce(&WlSurface) -> bool,
    ) -> Result<AsyncFlipRequest, &'static str> {
        let previous = self.last.take();
        let surface = source?;
        let generation = buffer_generation(surface);
        self.last = Some((surface.clone(), generation));
        let (old, before) = previous.ok_or("first_buffer")?;
        if surface != &old {
            return Err("source_changed");
        }
        if generation == before {
            return Err("no_new_buffer");
        }
        permitted(surface, grid, policy, now, force)?;
        Ok(AsyncFlipRequest {
            owner: Id::from_wayland_resource(surface),
        })
    }
}

fn permitted(
    surface: &WlSurface,
    grid: Grid,
    policy: VrrImmediatePolicy,
    now: MonoTime,
    force: impl FnOnce(&WlSurface) -> bool,
) -> Result<(), &'static str> {
    let hint = wants_async(surface);
    if !(hint && buffer_wants_async(surface) || force(surface)) {
        return Err(if hint {
            "buffer_not_permitted"
        } else {
            "no_async_hint"
        });
    }
    allows(grid, policy, || producer_interval(surface, now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use VrrImmediatePolicy::*;

    #[test]
    fn immediate_completion_does_not_move_the_fixed_vblank_grid() {
        use koke_timing::{ClockEvent, FlipLimits, FrameClock, VblankClock};
        let t = MonoTime::ORIGIN;
        let refresh = Duration::from_millis(16);
        let mut clock = VblankClock::new(
            refresh,
            FlipLimits {
                late: Duration::from_secs(1),
                lost: Duration::from_secs(2),
            },
        );
        clock.handle(completion(clock.grid(), false, t), t);
        let early = t.checked_add(refresh / 2).unwrap();
        clock.handle(completion(clock.grid(), true, early), early);
        assert_eq!(clock.next_target(early), t.checked_add(refresh).unwrap());
        let variable = Grid::Variable {
            shown: None,
            shortest: refresh,
        };
        assert_eq!(
            completion(variable, true, early),
            ClockEvent::Shown {
                at: early,
                refresh: None
            }
        );
    }

    #[test]
    fn alternating_clock_jitter_at_the_ceiling_does_not_request_tearing() {
        use super::super::content_rate::ContentRate;
        let shortest = Duration::from_nanos(6_944_444);
        let grid = Grid::Variable {
            shown: None,
            shortest,
        };
        let tick = Duration::from_nanos(1);
        for (pattern, eligible) in [
            ([shortest - tick, shortest + tick], false),
            ([shortest + tick, shortest - tick], false),
            ([shortest; 2], false),
            ([Duration::ZERO; 2], false),
            ([Duration::ZERO, shortest - tick], false),
            ([shortest + tick; 2], false),
            ([shortest - tick; 2], true),
        ] {
            let mut rate = ContentRate::default();
            let mut t = MonoTime::ORIGIN;
            rate.committed(t);
            for n in 0..16 {
                t = t.checked_add(pattern[n % 2]).unwrap();
                rate.committed(t);
                assert_eq!(
                    allows(grid, AboveCeiling, || rate.producer_interval(t)).is_ok(),
                    eligible && n >= 2,
                    "sample {n} of {pattern:?}"
                );
            }
        }
    }

    #[test]
    fn fixed_refresh_and_vrr_use_distinct_policies() {
        let shortest = Duration::from_millis(8);
        let fixed = Grid::Fixed {
            shown: None,
            refresh: shortest,
        };
        let variable = Grid::Variable {
            shown: None,
            shortest,
        };
        for policy in [AboveCeiling, Always, Never] {
            assert_eq!(allows(fixed, policy, || unreachable!()), Ok(()));
        }
        assert_eq!(allows(variable, Always, || unreachable!()), Ok(()));
        assert_eq!(allows(variable, Never, || unreachable!()), Err("vrr_never"));
        for interval in [None, Some(Duration::ZERO)] {
            assert_eq!(
                allows(variable, AboveCeiling, || interval),
                Err("cadence_unknown")
            );
        }
        for interval in [shortest, shortest * 2] {
            assert_eq!(
                allows(variable, AboveCeiling, || Some(interval)),
                Err("below_or_at_ceiling")
            );
        }
        assert_eq!(
            allows(variable, AboveCeiling, || Some(shortest / 2)),
            Ok(())
        );
    }
}
