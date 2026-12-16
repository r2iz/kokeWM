// SPDX-License-Identifier: GPL-3.0-or-later
//! The simulations' 1/240 s grid (ADR-006 decision 7): point `k` is `k/240` s after the
//! clock's origin, in exact integers. The built-in wobbly and the declared simulations step
//! on it, whatever the outputs' rates (m7-plan 4.5).

use koke_time::MonoTime;

const NUM: u128 = 6;
const DEN: u128 = 25_000_000;

/// The grid points a second.
pub(crate) const HZ: u128 = 240;

/// The last grid point at or before `t`, and how far `t` is past it (in `[0, 1)`).
/// `MonoTime`'s nanoseconds are below 2⁹⁵, so `· 6` never overflows `u128`.
pub(crate) fn floor(t: MonoTime) -> (u128, f64) {
    let scaled = t.since_origin().as_nanos() * NUM;
    (scaled / DEN, (scaled % DEN) as f64 / DEN as f64)
}

/// The first grid point whose time, rounded up to the nanosecond, is at or after `t`: a
/// time read back from a point is that point.
pub(crate) fn ceil(t: MonoTime) -> u128 {
    let (k, _) = floor(t);
    if nanos(k) < t.since_origin().as_nanos() {
        k + 1
    } else {
        k
    }
}

/// The time of grid point `k`, rounded up to the nanosecond.
#[cfg(test)]
pub(crate) fn time(k: u128) -> MonoTime {
    MonoTime::from_since_origin(std::time::Duration::from_nanos(
        u64::try_from(nanos(k)).expect("test points are within u64 nanoseconds"),
    ))
}

/// `⌈k · 25,000,000 / 6⌉`: the nanoseconds of point `k`, rounded up.
fn nanos(k: u128) -> u128 {
    (k * DEN).div_ceil(NUM)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_time::MonoTime;

    use super::{ceil, floor, time};

    fn at_ns(ns: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_nanos(ns))
    }

    #[test]
    fn grid_points_are_exact_240ths_of_a_second() {
        assert_eq!(floor(at_ns(0)), (0, 0.0));
        assert_eq!(ceil(at_ns(0)), 0);
        // 1/240 s is 4_166_666.67 ns: point 1 is at 4_166_667 ns, rounded up.
        assert_eq!(time(1), at_ns(4_166_667));
        assert_eq!(ceil(at_ns(4_166_666)), 1);
        assert_eq!(ceil(at_ns(4_166_667)), 1);
        assert_eq!(ceil(at_ns(4_166_668)), 2);
        assert_eq!(floor(at_ns(4_166_666)).0, 0);
        assert_eq!(floor(at_ns(4_166_667)).0, 1);
        // Point 3 is exactly 12.5 ms.
        assert_eq!(time(3), at_ns(12_500_000));
        assert_eq!(floor(at_ns(12_500_000)), (3, 0.0));
        assert_eq!(ceil(at_ns(12_500_000)), 3);
        // Halfway between points 3 and 4.
        let (k, f) = floor(at_ns(14_583_333));
        assert_eq!(k, 3);
        assert!((f - 0.5).abs() < 1e-6);
    }

    #[test]
    fn grid_points_round_trip_and_never_overflow() {
        for k in [0u128, 1, 2, 239, 240, 1_000_003, 240 * 86_400 * 365 * 100] {
            let t = time(k);
            assert_eq!(ceil(t), k, "point {k}");
            assert_eq!(floor(t).0, k, "point {k}");
        }
        let end = MonoTime::from_since_origin(Duration::new(u64::MAX, 999_999_999));
        let (k, f) = floor(end);
        assert!(f < 1.0);
        assert_eq!(ceil(end), k + 1);
    }
}
