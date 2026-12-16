// SPDX-License-Identifier: GPL-3.0-or-later
//! The common budget of users' shaders (m7-plan 4.7's 共通の予算, CX2-11): one output frame's
//! user draws, whatever draws them (a window's effect, a decoration's fill, a fill's first
//! generation or its rebuild after a device loss), are counted against one budget in the
//! order they are submitted. Pure.
//!
//! A candidate is its physical area (the pixels it may shade: its bounds within its damage
//! and the target) and its shader's cost: the checker's weighted instruction count `N` and its
//! samples `S`. It draws if, with the candidates drawn before it, the frame stays within every
//! limit ([`UserBudgetLimits`]): the count of draws, the sum of the areas against the output's
//! area, and the sum of `area × (N + 16·S)` (G0's weight, J-7199: an upper bound of the GPU time
//! of the measured instruction mix at 0.65 ps a unit on the A770). Otherwise it does not
//! ([`UserVerdict::Fallback`]) and counts nothing, so that a later, smaller one may still
//! draw. What a candidate that does not draw does instead is its caller's: an effect draws its
//! fallback, a fill keeps its previous content, a first generation or a rebuild waits for the
//! next frame. A candidate of no area draws nothing and never counts (J-7252).
//!
//! The arithmetic cannot overflow: the sums never pass their limits, and one candidate's
//! weight is computed in 128 bits.

use crate::user_lookup::MAX_USER_DRAWS;

/// What a sample counts as, in instructions (G0's weight, J-7199).
const SAMPLE_WEIGHT: u128 = 16;

/// What a user's shader costs a draw besides its area: what the checker found in it.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct UserShaderCost {
    /// Its weighted instruction count (`N`; the checker's, expanding instructions weighted).
    pub instructions: u32,
    /// Its samples, fetches and gathers (`S`).
    pub samples: u32,
}

/// The limits of one output frame's user draws.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct UserBudgetLimits {
    /// The most draws.
    pub draws: usize,
    /// The most area, in output areas: the sum of the draws' areas is at most this many
    /// times the output's.
    pub output_areas: u64,
    /// The most weight: the sum of the draws' `area × (N + 16·S)`.
    pub weight: u64,
}

impl UserBudgetLimits {
    /// The product's limits (m7-plan 4.7, choice (c) of G's round 2 from G0's proposal,
    /// J-7200): 8 draws, 3 output areas, a weight of 6×10⁹ (about 4 ms on the A770, twice the
    /// 2 ms of the user draws' GPU time budget). To be adjusted when real use says so.
    pub const PRODUCT: Self = Self {
        draws: MAX_USER_DRAWS,
        output_areas: 3,
        weight: 6_000_000_000,
    };
}

/// Whether a candidate draws.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum UserVerdict {
    /// It draws (and counts, unless it has no area).
    Draw,
    /// It is past a limit: it does not draw this frame (its caller draws the fallback, keeps
    /// the previous content or waits for the next frame), and counts nothing.
    Fallback,
}

/// One output frame's budget of user draws: see the module documentation.
#[derive(Clone, Debug)]
pub struct UserBudget {
    limits: UserBudgetLimits,
    /// The output's physical area.
    output_area: u64,
    /// What the draws so far took: never past the limits.
    draws: usize,
    area: u128,
    weight: u64,
}

impl UserBudget {
    /// The budget of a frame of an output of `output_area` physical pixels, with the product's
    /// limits.
    pub fn new(output_area: u64) -> Self {
        Self::with_limits(output_area, UserBudgetLimits::PRODUCT)
    }

    /// The budget of a frame of an output of `output_area` physical pixels, with `limits`.
    pub fn with_limits(output_area: u64, limits: UserBudgetLimits) -> Self {
        Self {
            limits,
            output_area,
            draws: 0,
            area: 0,
            weight: 0,
        }
    }

    /// Whether the next candidate, of `area` physical pixels and a shader of `cost`, draws;
    /// one that draws is counted.
    pub fn admit(&mut self, area: u64, cost: UserShaderCost) -> UserVerdict {
        if area == 0 {
            return UserVerdict::Draw;
        }
        let max_area = u128::from(self.output_area) * u128::from(self.limits.output_areas);
        let area_after = self.area + u128::from(area);
        let units = u128::from(cost.instructions) + SAMPLE_WEIGHT * u128::from(cost.samples);
        let weight = u128::from(area) * units;
        let weight_left = u128::from(self.limits.weight - self.weight);
        if self.draws >= self.limits.draws || area_after > max_area || weight > weight_left {
            return UserVerdict::Fallback;
        }
        self.draws += 1;
        self.area = area_after;
        // At most the limit, which is a u64.
        self.weight += u64::try_from(weight).unwrap_or(u64::MAX);
        UserVerdict::Draw
    }

    /// The draws counted so far.
    pub fn draws(&self) -> usize {
        self.draws
    }
}

#[cfg(test)]
mod tests {
    use super::{UserBudget, UserBudgetLimits, UserShaderCost, UserVerdict};

    const OUTPUT: u64 = 3840 * 2160;

    fn cost(instructions: u32, samples: u32) -> UserShaderCost {
        UserShaderCost {
            instructions,
            samples,
        }
    }

    /// The product's limits are G0's proposal as choice (c) adopted it.
    #[test]
    fn the_products_limits_are_choice_c() {
        assert_eq!(
            UserBudgetLimits::PRODUCT,
            UserBudgetLimits {
                draws: 8,
                output_areas: 3,
                weight: 6_000_000_000,
            }
        );
    }

    /// At most 8 draws a frame: the ninth, however cheap, falls back.
    #[test]
    fn the_ninth_draw_falls_back() {
        let mut budget = UserBudget::new(OUTPUT);
        for _ in 0..8 {
            assert_eq!(budget.admit(100, cost(1, 0)), UserVerdict::Draw);
        }
        assert_eq!(budget.admit(100, cost(1, 0)), UserVerdict::Fallback);
        assert_eq!(budget.draws(), 8);
    }

    /// The areas add up to at most 3 output areas: a draw that would pass it falls back and
    /// counts nothing, so a smaller one after it still draws.
    #[test]
    fn the_areas_add_up_to_three_outputs() {
        let mut budget = UserBudget::new(OUTPUT);
        for _ in 0..2 {
            assert_eq!(budget.admit(OUTPUT, cost(1, 0)), UserVerdict::Draw);
        }
        assert_eq!(budget.admit(OUTPUT + 1, cost(1, 0)), UserVerdict::Fallback);
        assert_eq!(budget.admit(OUTPUT, cost(1, 0)), UserVerdict::Draw);
        assert_eq!(budget.admit(1, cost(1, 0)), UserVerdict::Fallback);
        assert_eq!(budget.draws(), 3);
    }

    /// The weights `area × (N + 16·S)` add up to at most 6×10⁹: exactly the limit draws, one
    /// unit more falls back; a sample counts as 16 instructions.
    #[test]
    fn the_weights_add_up_to_the_limit() {
        let mut budget = UserBudget::new(OUTPUT);
        // 1,000,000 px × (4,000 + 16·125) = 6×10⁹.
        assert_eq!(budget.admit(1_000_000, cost(4_000, 125)), UserVerdict::Draw);
        assert_eq!(budget.admit(1, cost(1, 0)), UserVerdict::Fallback);

        let mut budget = UserBudget::new(OUTPUT);
        assert_eq!(budget.admit(1_000_000, cost(4_000, 124)), UserVerdict::Draw);
        assert_eq!(budget.admit(1_000, cost(16_000, 0)), UserVerdict::Draw);
        assert_eq!(budget.admit(1, cost(0, 1)), UserVerdict::Fallback);
        assert_eq!(budget.admit(16, cost(1, 0)), UserVerdict::Fallback);
        assert_eq!(budget.admit(15, cost(1, 0)), UserVerdict::Fallback);
    }

    /// A window-sized draw of a shader at the checker's bounds falls back: the measured worst
    /// mix of G0 (4,096 instructions, 16 samples) at a 1929×1242 window weighs about 1.04×10¹⁰.
    #[test]
    fn a_shader_at_the_bounds_over_a_window_falls_back() {
        let mut budget = UserBudget::new(OUTPUT);
        let window = 1929 * 1242;
        assert_eq!(budget.admit(window, cost(4_096, 16)), UserVerdict::Fallback);
        assert_eq!(budget.admit(window, cost(1_024, 4)), UserVerdict::Draw);
    }

    /// A draw of no area draws nothing and never counts (J-7252), even past the limits.
    #[test]
    fn a_draw_of_no_area_never_counts() {
        let mut budget = UserBudget::new(OUTPUT);
        for _ in 0..20 {
            assert_eq!(budget.admit(0, cost(u32::MAX, u32::MAX)), UserVerdict::Draw);
        }
        assert_eq!(budget.draws(), 0);
        for _ in 0..8 {
            budget.admit(1, cost(1, 0));
        }
        assert_eq!(budget.admit(0, cost(1, 0)), UserVerdict::Draw);
        assert_eq!(budget.admit(1, cost(1, 0)), UserVerdict::Fallback);
    }

    /// The largest values overflow nothing: they fall back.
    #[test]
    fn the_largest_values_fall_back_without_overflow() {
        let limits = UserBudgetLimits {
            draws: usize::MAX,
            output_areas: u64::MAX,
            weight: u64::MAX,
        };
        let mut budget = UserBudget::with_limits(u64::MAX, limits);
        assert_eq!(
            budget.admit(u64::MAX, cost(u32::MAX, u32::MAX)),
            UserVerdict::Fallback
        );
        assert_eq!(budget.admit(u64::MAX, cost(0, 0)), UserVerdict::Draw);
        assert_eq!(budget.admit(u64::MAX, cost(0, 0)), UserVerdict::Draw);
        assert_eq!(budget.admit(1, cost(1, 0)), UserVerdict::Draw);
        assert_eq!(budget.admit(u64::MAX, cost(1, 0)), UserVerdict::Fallback);
        let mut tiny = UserBudget::new(0);
        assert_eq!(tiny.admit(1, cost(0, 0)), UserVerdict::Fallback);
    }
}
