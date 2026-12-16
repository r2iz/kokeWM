// SPDX-License-Identifier: GPL-3.0-or-later
//! KIR1's hypot (m7-plan 4.3): one algorithm, defined here, that every evaluator of KIR1 runs
//! step for step: this crate's solver and the C# SDK's `SimulationMath.Hypot` (which its
//! reference `IrMath.Apply` and `IrBuilder`'s folding use). It is built only from IEEE 754's
//! correctly rounded operations (exact scaling by powers of two, mul, add, sub, div, fused
//! multiply-add, sqrt, compares), never a libm, so that both sides give the same bits on any
//! machine and any .NET.
//!
//! Its error is below 1 ulp (faithful), and it is correctly rounded but for exact values
//! within a hair of a midpoint between two doubles and for subnormal results, which the
//! scaling back rounds a second time (KIR1 flushes them; `hypot/tests.rs` measures both
//! against exact integer arithmetic).

const EXPONENT: u64 = 0x7ff0_0000_0000_0000;
const TWO_POW_600: f64 = f64::from_bits((1023 + 600) << 52);
const TWO_POW_MINUS_600: f64 = f64::from_bits((1023 - 600) << 52);
/// The NaN it gives (positive, quiet), whatever NaN it was given.
const NAN: f64 = f64::from_bits(0x7ff8_0000_0000_0000);

/// √(a² + b²), as IEEE 754's hypot: +inf if either is infinite (a NaN in the other too), else
/// NaN if either is NaN, else |a| for b = ±0; no overflow or underflow but the result's own.
///
/// Steps (x = max(|a|, |b|), y = min, biased exponents ex, ey):
/// 1. ex − ey > 27: y/x < 2^-27, so √(x² + y²) < x(1 + 2^-55), below x's upper midpoint: x.
/// 2. x is scaled by 2^-600 at ex > 1423, by 2^600 at ex < 623 (y with it, exactly), so that
///    x², y² and the error terms below are normal and finite.
/// 3. h = √(x·x + y²) is within 2 ulp; one Newton step from it, with the excess
///    h² − x² − y² taken from the products' exact errors (fused multiply-adds), corrects it:
///    h − excess / 2h, rounded once.
/// 4. Scaled back.
pub(crate) fn hypot(a: f64, b: f64) -> f64 {
    let (a, b) = (a.abs(), b.abs());
    if a == f64::INFINITY || b == f64::INFINITY {
        return f64::INFINITY;
    }
    if a.is_nan() || b.is_nan() {
        return NAN;
    }
    let (x, y) = if a < b { (b, a) } else { (a, b) };
    let (ex, ey) = (biased_exponent(x), biased_exponent(y));
    if y == 0.0 || ex - ey > 27 {
        return x;
    }
    let (into, back) = if ex > 1023 + 400 {
        (TWO_POW_MINUS_600, TWO_POW_600)
    } else if ex < 1023 - 400 {
        (TWO_POW_600, TWO_POW_MINUS_600)
    } else {
        (1.0, 1.0)
    };
    let (x, y) = (x * into, y * into);
    let yy = y * y;
    let h = x.mul_add(x, yy).sqrt();
    let (xx, hh) = (x * x, h * h);
    let excess = (-y).mul_add(y, hh - xx) + (h.mul_add(h, -hh) - x.mul_add(x, -xx));
    (h - excess / (2.0 * h)) * back
}

fn biased_exponent(v: f64) -> i32 {
    ((v.to_bits() & EXPONENT) >> 52) as i32
}

#[cfg(test)]
mod tests;
