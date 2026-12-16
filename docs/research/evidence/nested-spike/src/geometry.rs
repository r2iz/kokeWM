// SPDX-License-Identifier: GPL-3.0-or-later
//! Host logical size and fractional scale to buffer pixels (fractional-scale-v1 rounding).

use crate::window::Logical;

/// Buffer pixels for a toplevel of `logical` size at `scale120` (120 = 1.0).
///
/// Each edge is rounded half away from zero, as fractional-scale-v1 specifies for toplevels,
/// and clamped to `max_px`.
pub fn buffer_px(logical: Logical, scale120: u32, max_px: u32) -> (u32, u32) {
    let edge = |l: i32| {
        let n = l.max(1) as u64 * scale120 as u64;
        (((n + 60) / 120) as u32).clamp(1, max_px)
    };
    (edge(logical.0), edge(logical.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_at_scale_one() {
        assert_eq!(buffer_px((1280, 800), 120, 8192), (1280, 800));
    }

    #[test]
    fn one_and_a_half_is_exact_for_even_edges() {
        assert_eq!(buffer_px((1280, 720), 180, 8192), (1920, 1080));
    }

    #[test]
    fn half_rounds_away_from_zero() {
        assert_eq!(buffer_px((853, 1), 180, 8192), (1280, 2));
    }

    #[test]
    fn clamped_to_max() {
        assert_eq!(buffer_px((6000, 10), 240, 8192), (8192, 20));
    }
}
