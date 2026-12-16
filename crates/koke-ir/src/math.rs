// SPDX-License-Identifier: GPL-3.0-or-later
//! The meaning of KIR1's ops where Rust's own operator is not already it (m7-plan 4.3's
//! typed table). The C# reference and the SDK's folding implement these same formulas.

const EXPONENT: u64 = 0x7ff0_0000_0000_0000;
const SIGN: u64 = 0x8000_0000_0000_0000;

/// A subnormal becomes 0 with its sign; every other value (zeros too) stays.
#[inline(always)]
pub(crate) fn flush(v: f64) -> f64 {
    let bits = v.to_bits();
    if bits & EXPONENT == 0 {
        f64::from_bits(bits & SIGN)
    } else {
        v
    }
}

// Add, sub, mul and div give IEEE's result flushed, but never let the hardware make a
// subnormal: an Intel FPU that makes one from normal operands takes a microcode assist (about
// 35 ns, 12 adds; docs/research/evidence/m7-e0/), which flushing afterwards does not avoid.
// Where a result could be subnormal the operands are scaled by 2^600, which is exact, and
// the scaled result decides between a normal result (scaled back, exactly), the smallest
// normal (the subnormal rounding that lands on it) and a signed 0.

const UP: f64 = f64::from_bits((1023 + 600) << 52);
const DOWN: f64 = f64::from_bits((1023 - 600) << 52);
/// f64::MIN_POSITIVE · 2^600.
const SCALED_MIN: f64 = f64::from_bits((1 + 600) << 52);
/// The f64 just below SCALED_MIN: the subnormal grid's midpoint below MIN_POSITIVE, scaled.
/// A value at or above it rounds (ties to even) to MIN_POSITIVE, a value below to a
/// subnormal.
const SCALED_TIE: f64 = f64::from_bits(((1 + 600) << 52) - 1);

#[inline(always)]
fn biased_exponent(v: f64) -> i32 {
    ((v.to_bits() & EXPONENT) >> 52) as i32
}

/// A scaled result in [2^-477, 2^-420) as the unscaled one: `above` says whether the exact
/// scaled value is at least SCALED_TIE when the rounded one is exactly SCALED_TIE.
#[inline(never)]
fn unscale(scaled: f64, above: impl FnOnce() -> bool) -> f64 {
    if scaled >= SCALED_MIN {
        normal(scaled)
    } else if scaled == SCALED_TIE && above() {
        f64::MIN_POSITIVE
    } else {
        0.0
    }
}

/// a + b. A subnormal sum needs both operands below 2^-969 (the larger one's ulp bounds
/// it), so operands with a biased exponent of 64 or more take the hardware's add as it is.
#[inline(always)]
pub(crate) fn add(a: f64, b: f64) -> f64 {
    const LARGE: u64 = 0x7c00_0000_0000_0000;
    if (a.to_bits() | b.to_bits()) & LARGE != 0 {
        return a + b;
    }
    small_add(a, b)
}

#[inline(never)]
fn small_add(a: f64, b: f64) -> f64 {
    // A sum below MIN_POSITIVE is exact (both are multiples of the subnormal grid), so the
    // scaled sum is too; one at or above it rounds in the normal range, where scaling
    // commutes with rounding.
    let s = a * UP + b * UP;
    if s.abs() < SCALED_MIN {
        0.0f64.copysign(s)
    } else {
        normal(s.abs()).copysign(s)
    }
}

/// A scaled magnitude at or above SCALED_MIN, unscaled. The compiler may turn the callers'
/// branches into selects and compute this on the other side too, so its multiply is made
/// unable to give a subnormal.
#[inline(always)]
fn normal(scaled: f64) -> f64 {
    scaled.max(SCALED_MIN) * DOWN
}

/// a - b (IEEE's a + (-b), signed zeros included).
#[inline(always)]
pub(crate) fn sub(a: f64, b: f64) -> f64 {
    add(a, -b)
}

/// a · b. With biased exponents summing to 1024 or more the product is at least
/// MIN_POSITIVE (or 0, inf, NaN).
#[inline(always)]
pub(crate) fn mul(a: f64, b: f64) -> f64 {
    let (ea, eb) = (biased_exponent(a), biased_exponent(b));
    if ea + eb >= 1024 || ea == 0 || eb == 0 {
        return a * b;
    }
    small_mul(a, b, ea + eb)
}

#[inline(never)]
fn small_mul(a: f64, b: f64, exponents: i32) -> f64 {
    let sign = (a.to_bits() ^ b.to_bits()) & SIGN;
    // Below 2^-1074 the product rounds to 0 or the least subnormal.
    let magnitude = if exponents - 2046 <= -1076 {
        0.0
    } else {
        // |a| < 1 here (the other is at least 2^-1022), so scaling it cannot overflow.
        let (sa, sb) = (a.abs() * UP, b.abs());
        let p = sa * sb;
        unscale(p, || sa.mul_add(sb, -p) >= 0.0)
    };
    f64::from_bits(magnitude.to_bits() | sign)
}

/// a / b. With a biased exponent difference of -1021 or more the quotient is at least
/// MIN_POSITIVE (or 0, inf, NaN).
#[inline(always)]
pub(crate) fn div(a: f64, b: f64) -> f64 {
    let (ea, eb) = (biased_exponent(a), biased_exponent(b));
    if ea - eb >= -1021 || ea == 0 || eb == 0 || eb == 2047 {
        return a / b;
    }
    small_div(a, b, ea - eb)
}

#[inline(never)]
fn small_div(a: f64, b: f64, difference: i32) -> f64 {
    let sign = (a.to_bits() ^ b.to_bits()) & SIGN;
    let magnitude = if difference <= -1076 {
        0.0
    } else {
        // |a| < 4 and |b| >= 1 here, so the scaled quotient and its remainder are normal.
        let (sa, sb) = (a.abs() * UP, b.abs());
        let q = sa / sb;
        unscale(q, || (-q).mul_add(sb, sa) >= 0.0)
    };
    f64::from_bits(magnitude.to_bits() | sign)
}

/// .NET's `Math.Min`: NaN wins, -0 is below 0.
#[inline]
pub(crate) fn min(a: f64, b: f64) -> f64 {
    if a != b {
        if a.is_nan() || a < b { a } else { b }
    } else if a.is_sign_negative() {
        a
    } else {
        b
    }
}

/// .NET's `Math.Max`: NaN wins, 0 is above -0.
#[inline]
pub(crate) fn max(a: f64, b: f64) -> f64 {
    if a != b {
        if a.is_nan() || a > b { a } else { b }
    } else if a.is_sign_negative() {
        b
    } else {
        a
    }
}

/// .NET's `Math.Clamp` order without its throw: below `lo` is `lo`, else above `hi` is `hi`.
#[inline]
pub(crate) fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// The truncated remainder, moved up by |b| when it is negative.
#[inline]
pub(crate) fn rem_euclid(a: f64, b: f64) -> f64 {
    let r = a % b;
    if r >= 0.0 || r.is_nan() {
        r
    } else if r.to_bits() & EXPONENT != 0 {
        add(r, b.abs())
    } else {
        subnormal_plus(r, b.abs())
    }
}

/// r + m for a subnormal r (the remainder is not flushed) without letting the hardware read
/// r: a subnormal operand of the scaling multiply takes the same assist as a subnormal
/// result. A subnormal remainder is a multiple of b's ulp, so m's biased exponent is below
/// 53 and the sum is in small_add's band; r · 2^600 is its integer significand · 2^-474.
#[inline(never)]
fn subnormal_plus(r: f64, m: f64) -> f64 {
    const SCALED_ULP: f64 = f64::from_bits((1023 - 474) << 52);
    let scaled_r = ((r.to_bits() & !SIGN) as f64 * SCALED_ULP).copysign(r);
    let s = scaled_r + m * UP;
    if s.abs() < SCALED_MIN {
        0.0f64.copysign(s)
    } else {
        normal(s.abs()).copysign(s)
    }
}

/// An i32 register's value (registers hold exact i32 values; anything else saturates).
#[inline(always)]
pub(crate) fn int(v: f64) -> i32 {
    v as i32
}

#[inline(always)]
pub(crate) fn truth(b: bool) -> f64 {
    if b { 1.0 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The definition: IEEE's result (the hardware's, assists and all), then flushed.
    fn reference(op: fn(f64, f64) -> f64, a: f64, b: f64) -> f64 {
        flush(op(flush(a), flush(b)))
    }

    fn same(x: f64, y: f64) -> bool {
        x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan())
    }

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        /// A normal f64 with a biased exponent in `lo..=hi`, any mantissa and sign.
        fn normal(&mut self, lo: u64, hi: u64) -> f64 {
            let r = self.next();
            let exponent = lo + (r >> 11) % (hi - lo + 1);
            f64::from_bits((r & (1 << 63)) | (exponent << 52) | (self.next() & ((1 << 52) - 1)))
        }
    }

    const SPECIAL: [f64; 12] = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        f64::MIN_POSITIVE,
        -f64::MIN_POSITIVE,
        f64::MAX,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        1e-300,
        3e-308,
    ];

    fn agrees(
        name: &str,
        ours: fn(f64, f64) -> f64,
        ieee: fn(f64, f64) -> f64,
        pairs: &[(f64, f64)],
    ) {
        for &(a, b) in pairs {
            // The solver's operands are never subnormal.
            let (want, got) = (reference(ieee, a, b), ours(flush(a), flush(b)));
            assert!(
                same(want, got),
                "{name}({a:e}, {b:e}) = {got:e}, IEEE then flush: {want:e}"
            );
        }
    }

    /// Biased exponent ranges of a and b.
    type Band = ((u64, u64), (u64, u64));

    fn pairs(rng: &mut Rng, bands: &[Band]) -> Vec<(f64, f64)> {
        let mut out: Vec<(f64, f64)> = SPECIAL
            .iter()
            .flat_map(|&a| SPECIAL.iter().map(move |&b| (a, b)))
            .collect();
        for &((alo, ahi), (blo, bhi)) in bands {
            for _ in 0..200_000 {
                out.push((rng.normal(alo, ahi), rng.normal(blo, bhi)));
            }
        }
        out
    }

    #[test]
    fn add_and_sub_are_ieee_then_flushed() {
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        // Both tiny (the exact scaled path), around its edge, and anywhere.
        let ps = pairs(
            &mut rng,
            &[
                ((1, 63), (1, 63)),
                ((50, 70), (50, 70)),
                ((1, 2046), (1, 2046)),
                ((1, 3), (1, 3)),
            ],
        );
        agrees("add", add, |a, b| a + b, &ps);
        agrees("sub", sub, |a, b| a - b, &ps);
        // Cancellations that land on subnormals: b next to -a.
        for _ in 0..200_000 {
            let a = rng.normal(1, 60);
            let b = -f64::from_bits(a.to_bits() ^ (rng.next() & 0xffff));
            agrees("add", add, |a, b| a + b, &[(a, b)]);
        }
    }

    #[test]
    fn mul_is_ieee_then_flushed() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        // Exponent sums around -1022 (the band and both sides), deep below, and anywhere.
        let ps = pairs(
            &mut rng,
            &[
                ((500, 524), (500, 524)),
                ((1, 600), (1, 600)),
                ((1, 2046), (1, 2046)),
                ((1, 40), (900, 1100)),
            ],
        );
        agrees("mul", mul, |a, b| a * b, &ps);
        // Products next to the tie between the largest subnormal and the smallest normal.
        let tie = f64::from_bits(f64::MIN_POSITIVE.to_bits() - 1);
        for _ in 0..200_000 {
            let b = rng.normal(512, 523);
            let a = f64::from_bits(
                (tie / b)
                    .to_bits()
                    .wrapping_add(rng.next() % 5)
                    .wrapping_sub(2),
            );
            agrees(
                "mul",
                mul,
                |a, b| a * b,
                &[(a, b), (f64::MIN_POSITIVE, 1.0 - f64::EPSILON / 2.0)],
            );
        }
        let (a, b) = (
            f64::from_bits(0x3fff_ffff_ffff_ffff) * 2f64.powi(-512),
            2f64.powi(-511),
        );
        assert_eq!(
            mul(a, b),
            f64::MIN_POSITIVE,
            "the exact tie rounds to the even MIN_POSITIVE"
        );
    }

    #[test]
    fn rem_euclid_is_ieee_then_flushed_with_its_remainder_unflushed() {
        let ieee = |a: f64, b: f64| {
            let r = a % b;
            if r < 0.0 { r + b.abs() } else { r }
        };
        let mut rng = Rng(0x6a09_e667_f3bc_c908);
        // Divisors of a biased exponent below 53 leave subnormal remainders (negative ones
        // for negative dividends); dividends near them and far above them.
        let mut ps = pairs(
            &mut rng,
            &[
                ((1, 60), (1, 52)),
                ((1, 2046), (1, 52)),
                ((1, 2046), (1, 2046)),
            ],
        );
        ps.extend([
            (-3e-308, 2.5e-308),
            (-1.01e-307, 1e-307),
            (-1e308, 2.3e-308),
            (-f64::MAX, 3.1e-308),
            (-f64::MAX, -3.1e-308),
        ]);
        // The solver flushes the result (rem_euclid itself leaves that to it).
        agrees("rem_euclid", |a, b| flush(rem_euclid(a, b)), ieee, &ps);
    }

    #[test]
    fn div_is_ieee_then_flushed() {
        let mut rng = Rng(0xd1b5_4a32_d192_ed03);
        let ps = pairs(
            &mut rng,
            &[
                ((1, 30), (1020, 1060)),
                ((1, 2046), (1, 2046)),
                ((1, 5), (1023, 1100)),
                ((300, 400), (1300, 1450)),
            ],
        );
        agrees("div", div, |a, b| a / b, &ps);
        let tie = f64::from_bits(f64::MIN_POSITIVE.to_bits() - 1);
        for _ in 0..200_000 {
            let b = rng.normal(1023, 1040);
            let a = f64::from_bits(
                (tie * b)
                    .to_bits()
                    .wrapping_add(rng.next() % 5)
                    .wrapping_sub(2),
            );
            agrees("div", div, |a, b| a / b, &[(a, b)]);
        }
    }
}
