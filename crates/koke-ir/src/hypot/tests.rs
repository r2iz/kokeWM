// SPDX-License-Identifier: GPL-3.0-or-later
//! hypot against an exact reference (integer arithmetic on significands: no floating point
//! grades a result), and the stream whose bits the C# SDK must give too.

use std::cmp::Ordering::{self, Equal, Greater, Less};

use super::hypot;
use crate::{EntrySpec, Input, Interface, Phase, Program, Slot, Solver, Stores, Ty};

/// A non-negative dyadic number m · 2^e.
#[derive(Clone, Copy, Debug)]
struct Dyadic {
    m: u64,
    e: i32,
}

impl Dyadic {
    const ZERO: Dyadic = Dyadic { m: 0, e: 0 };
    /// MAX + ulp(MAX)/2: the least magnitude that rounds to infinity.
    const OVERFLOW: Dyadic = Dyadic {
        m: (1 << 54) - 1,
        e: 970,
    };

    /// A finite f64's magnitude.
    fn of(v: f64) -> Dyadic {
        let bits = v.to_bits() & !(1 << 63);
        let exponent = (bits >> 52) as i32;
        let fraction = bits & ((1 << 52) - 1);
        if exponent == 0 {
            Dyadic {
                m: fraction,
                e: -1074,
            }
        } else {
            Dyadic {
                m: fraction | 1 << 52,
                e: exponent - 1075,
            }
        }
    }

    /// The midpoint of self and its neighbour `other` (exponents differ by at most 1).
    fn mid(self, other: Dyadic) -> Dyadic {
        let e = self.e.min(other.e);
        Dyadic {
            m: (self.m << (self.e - e)) + (other.m << (other.e - e)),
            e: e - 1,
        }
    }

    /// Its square: a significand below 2^110 and an exponent.
    fn square(self) -> Term {
        let m = u128::from(self.m);
        Term {
            q: m * m,
            e: 2 * self.e,
        }
    }
}

/// q · 2^e.
#[derive(Clone, Copy, Debug)]
struct Term {
    q: u128,
    e: i32,
}

impl Term {
    /// The least power of two above it, as an exponent.
    fn top(self) -> i32 {
        (128 - self.q.leading_zeros()) as i32 + self.e
    }
}

/// A 256-bit unsigned integer, least significant limb first.
#[derive(Clone, Copy)]
struct Wide([u64; 4]);

impl Wide {
    /// q · 2^shift, or None past 256 bits.
    fn of(q: u128, shift: i32) -> Option<Wide> {
        let mut out = [0u64; 4];
        if q == 0 {
            return Some(Wide(out));
        }
        let shift = u32::try_from(shift).ok()?;
        if 128 - q.leading_zeros() + shift > 256 {
            return None;
        }
        let (limb, bit) = ((shift / 64) as usize, shift % 64);
        for (i, word) in [q as u64, (q >> 64) as u64].into_iter().enumerate() {
            if limb + i < 4 {
                out[limb + i] |= word << bit;
            }
            if bit > 0 && limb + i + 1 < 4 {
                out[limb + i + 1] |= word >> (64 - bit);
            }
        }
        Some(Wide(out))
    }

    fn add(self, other: Wide) -> Option<Wide> {
        let mut out = [0u64; 4];
        let mut carry = false;
        for (i, slot) in out.iter_mut().enumerate() {
            let (s, c1) = self.0[i].overflowing_add(other.0[i]);
            let (s, c2) = s.overflowing_add(u64::from(carry));
            *slot = s;
            carry = c1 || c2;
        }
        (!carry).then_some(Wide(out))
    }

    fn cmp(&self, other: &Wide) -> Ordering {
        (0..4)
            .rev()
            .map(|i| self.0[i].cmp(&other.0[i]))
            .find(|o| *o != Equal)
            .unwrap_or(Equal)
    }
}

/// The order of two terms, exactly (None past 256 bits).
fn compare(a: Term, b: Term) -> Option<Ordering> {
    match (a.q, b.q) {
        (0, 0) => return Some(Equal),
        (0, _) => return Some(Less),
        (_, 0) => return Some(Greater),
        _ => {}
    }
    let f = a.e.min(b.e);
    Some(Wide::of(a.q, a.e - f)?.cmp(&Wide::of(b.q, b.e - f)?))
}

/// The sign of x² + y² − z², exactly, for y ≤ x (None when it needs more than 256 bits: z far
/// off).
fn excess(x: Dyadic, y: Dyadic, z: Dyadic) -> Option<Ordering> {
    let (xs, ys, zs) = (x.square(), y.square(), z.square());
    if ys.q == 0 {
        return compare(xs, zs);
    }
    // A y² below the lowest bit of x² and z² decides only between equal ones.
    let low = [xs, zs].into_iter().filter(|t| t.q != 0).map(|t| t.e).min();
    if low.is_some_and(|low| ys.top() <= low) {
        return Some(match compare(xs, zs)? {
            Equal => Greater,
            o => o,
        });
    }
    let f = [xs, ys, zs]
        .into_iter()
        .filter(|t| t.q != 0)
        .map(|t| t.e)
        .min()?;
    let at = |t: Term| Wide::of(t.q, if t.q == 0 { 0 } else { t.e - f });
    Some(at(xs)?.add(at(ys)?)?.cmp(&at(zs)?))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grade {
    /// The exact value rounded to nearest, ties to even.
    Correct,
    /// One of the two doubles around the exact value (an error below 1 ulp).
    Faithful,
    Off,
}

/// How `r` stands to the exact √(a² + b²) of finite `a` and `b`.
fn grade(a: f64, b: f64, r: f64) -> Grade {
    // The smaller one second: excess passes over a y² far below x².
    let (a, b) = if a.abs() < b.abs() { (b, a) } else { (a, b) };
    let (x, y) = (Dyadic::of(a), Dyadic::of(b));
    let order = |z: Dyadic| excess(x, y, z);
    if r.is_nan() || r.is_sign_negative() {
        return Grade::Off;
    }
    if r.is_infinite() {
        return if matches!(order(Dyadic::OVERFLOW), Some(Greater | Equal)) {
            Grade::Correct
        } else {
            Grade::Off
        };
    }
    if r == 0.0 {
        return if order(Dyadic::ZERO) == Some(Equal) {
            Grade::Correct
        } else {
            Grade::Off
        };
    }
    let here = Dyadic::of(r);
    let even = r.to_bits() & 1 == 0;
    let below = Dyadic::of(f64::from_bits(r.to_bits() - 1));
    let above = (r != f64::MAX).then(|| Dyadic::of(f64::from_bits(r.to_bits() + 1)));
    let high_mid = above.map_or(Dyadic::OVERFLOW, |q| here.mid(q));
    let rounds_here =
        |o: Option<Ordering>, side: Ordering| o == Some(side) || (even && o == Some(Equal));
    if rounds_here(order(below.mid(here)), Greater) && rounds_here(order(high_mid), Less) {
        Grade::Correct
    } else if order(below) == Some(Greater) && above.is_none_or(|q| order(q) == Some(Less)) {
        Grade::Faithful
    } else {
        Grade::Off
    }
}

/// SplitMix64, the shared stream's generator (the C# test has the same).
struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A pair of the shared stream: any bits for a, and for b any bits (v even) or v's sign
    /// and fraction with a's exponent less 0..=31 (floored at 0), so that half the pairs take
    /// the scaled path's every branch.
    fn pair(&mut self) -> (f64, f64) {
        let (u, v) = (self.next(), self.next());
        let b = if v & 1 == 0 {
            v
        } else {
            let exponent = ((u >> 52) & 0x7ff).saturating_sub((v >> 1) & 31);
            (v & 0x800f_ffff_ffff_ffff) | exponent << 52
        };
        (f64::from_bits(u), f64::from_bits(b))
    }

    /// A finite f64 of a biased exponent in `lo..=hi`, any fraction and sign.
    fn with_exponent(&mut self, lo: u64, hi: u64) -> f64 {
        let r = self.next();
        let exponent = lo + (r >> 11) % (hi - lo + 1);
        f64::from_bits((r & 1 << 63) | exponent << 52 | (self.next() & ((1 << 52) - 1)))
    }
}

/// The generator is SplitMix64 itself (its reference outputs from seed 1234567), so that the
/// shared stream can be made again from testdata/hypot-bits.txt's description alone.
#[test]
fn the_generator_is_splitmix64() {
    let mut rng = SplitMix(1_234_567);
    let first: Vec<u64> = (0..3).map(|_| rng.next()).collect();
    assert_eq!(
        first,
        [
            6457827717110365317,
            3203168211198807973,
            9817491932198370423
        ]
    );
}

/// testdata/hypot-bits.txt: the stream and the FNV-1a digests of its results.
struct Shared {
    seed: u64,
    pairs: u64,
    raw: u64,
    kir1: u64,
}

impl Shared {
    fn read() -> Shared {
        let text = include_str!("../../testdata/hypot-bits.txt");
        let field = |name: &str| {
            let line = text
                .lines()
                .find_map(|l| l.strip_prefix(name)?.strip_prefix(' '))
                .unwrap_or_else(|| panic!("no {name} line"));
            match line.trim().strip_prefix("0x") {
                Some(hex) => u64::from_str_radix(hex, 16).unwrap(),
                None => line.trim().parse().unwrap(),
            }
        };
        Shared {
            seed: field("seed"),
            pairs: field("pairs"),
            raw: field("raw"),
            kir1: field("kir1"),
        }
    }
}

struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn eat(&mut self, v: f64) {
        for byte in v.to_bits().to_le_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// `out = hypot(a, b)` as KIR1, unwatched, and a run of it.
struct Solved {
    program: Program,
    solver: Solver,
    out: Vec<f64>,
}

impl Solved {
    fn new() -> Solved {
        let mut code = b"KIR1".to_vec();
        code.extend(1u16.to_le_bytes());
        code.push(0);
        code.extend(2u16.to_le_bytes());
        code.extend(0u32.to_le_bytes());
        code.extend(1u16.to_le_bytes());
        code.push(5);
        code.extend(b"frame");
        code.extend(4u32.to_le_bytes());
        for (op, a, b) in [(3u8, 0u16, 0u16), (3, 1, 0), (51, 0, 1), (4, 0, 2)] {
            code.extend([op, 0]);
            code.extend([a, b, 0].iter().flat_map(|v| v.to_le_bytes()));
        }
        let interface = Interface::new(
            vec![Input::frame("a"), Input::frame("b")],
            vec![Slot::new("out", Ty::F64)],
            vec![
                EntrySpec::new("frame", Phase::Frame, Stores::EverySlot, 4096)
                    .without_finite_watch(),
            ],
        )
        .unwrap();
        let program = Program::check(&code, &interface).unwrap();
        let out = program.new_state();
        Solved {
            program,
            solver: Solver::default(),
            out,
        }
    }

    fn run(&mut self, a: f64, b: f64) -> f64 {
        let entry = self.program.entry("frame").unwrap();
        self.solver
            .run(&self.program, entry, &mut self.out, &[a, b])
            .unwrap();
        self.out[0]
    }
}

/// The bits the C# SDK's `SimulationMath.Hypot` and its reference `IrMath.Apply` must give
/// too: the algorithm on the shared stream as it is, and KIR1's hypot (operands and result
/// flushed) through the solver. Also how often glibc's hypot differs (said, not held).
#[test]
fn the_shared_stream_gives_the_shared_bits() {
    let shared = Shared::read();
    assert!(shared.pairs >= 1_000_000);
    let mut rng = SplitMix(shared.seed);
    let mut solved = Solved::new();
    let (mut raw, mut kir1) = (Fnv::new(), Fnv::new());
    let (mut libm, mut libm_inexact) = (0u64, 0u64);
    for _ in 0..shared.pairs {
        let (a, b) = rng.pair();
        let r = hypot(a, b);
        raw.eat(r);
        kir1.eat(solved.run(a, b));
        let theirs = a.hypot(b);
        if r.to_bits() != theirs.to_bits() && !(r.is_nan() && theirs.is_nan()) {
            libm += 1;
            libm_inexact += u64::from(grade(a, b, theirs) != Grade::Correct);
        }
    }
    eprintln!(
        "hypot stream: {} pairs, raw {:#018x}, kir1 {:#018x}; glibc's hypot differs on {libm}, \
         {libm_inexact} of them not correctly rounded by glibc",
        shared.pairs, raw.0, kir1.0
    );
    assert_eq!(
        (raw.0, kir1.0),
        (shared.raw, shared.kir1),
        "the digests (raw, kir1) of testdata/hypot-bits.txt"
    );
}

/// Grades every pair of `pairs` (finite operands) and returns how many were not correctly
/// rounded; any result off by 1 ulp or more fails.
fn graded(set: &str, pairs: impl Iterator<Item = (f64, f64)>) -> (u64, u64) {
    let (mut count, mut inexact, mut subnormal) = (0u64, 0u64, 0u64);
    for (a, b) in pairs {
        if !(a.is_finite() && b.is_finite()) {
            continue;
        }
        count += 1;
        let r = hypot(a, b);
        match grade(a, b, r) {
            Grade::Correct => {}
            Grade::Faithful => {
                inexact += 1;
                subnormal += u64::from(r < f64::MIN_POSITIVE);
            }
            Grade::Off => panic!(
                "{set}: hypot({a:e} [{:#x}], {b:e} [{:#x}]) = {r:e} [{:#x}] is 1 ulp or more off",
                a.to_bits(),
                b.to_bits(),
                r.to_bits()
            ),
        }
    }
    eprintln!(
        "hypot {set}: {count} pairs, {inexact} not correctly rounded ({:.3e}), {subnormal} of them \
         subnormal results (scaled back with a second rounding)",
        inexact as f64 / count as f64
    );
    (count, inexact)
}

/// Pairs whose exact hypot lies within a hair of a midpoint between two doubles: b is
/// √((M − a)(M + a)) for the midpoint M above a first hypot of a and a random b0 of an exponent
/// 1..=27 below a's (the rounding is then decided far below the last bit).
fn near_midpoints(rng: &mut SplitMix, n: usize) -> Vec<(f64, f64)> {
    (0..n)
        .map(|_| {
            let x = rng.with_exponent(1023 - 450, 1023 + 450).abs();
            let gap = 1 + rng.next() % 27;
            let ex = (x.to_bits() >> 52) & 0x7ff;
            let y0 = rng.with_exponent(ex - gap, ex - gap).abs();
            let r = x.hypot(y0);
            let half = (f64::from_bits(r.to_bits() + 1) - r) / 2.0;
            let y = (((r - x) + half) * (r + x + half)).sqrt();
            (x, y)
        })
        .collect()
}

/// Exact Pythagorean triples (m² − n², 2mn, m² + n²) scaled by a power of two.
fn triples(rng: &mut SplitMix, n: usize) -> Vec<(f64, f64, f64)> {
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let (m, k) = (1 + rng.next() % (1 << 26), 1 + rng.next() % (1 << 26));
        if m <= k {
            continue;
        }
        let (a, b, c) = (
            (m * m - k * k) as f64,
            (2 * m * k) as f64,
            (m * m + k * k) as f64,
        );
        let scale = 2f64.powi((rng.next() % 1900) as i32 - 970);
        let (a, b, c) = (a * scale, b * scale, c * scale);
        if [a, b].iter().all(|v| v.is_normal()) && c.is_finite() {
            out.push((a, b, c));
        }
    }
    out
}

/// At most 1 ulp, against the exact value, on more than 10^6 seeded pairs: the shared stream,
/// pairs of every exponent gap of the scaled path, pairs whose rounding is decided far below
/// the last bit, and exact triples (which must come out exact). Says what fraction is not
/// correctly rounded.
#[test]
fn hypot_is_within_one_ulp_of_the_exact_value() {
    let shared = Shared::read();
    let mut stream = SplitMix(shared.seed);
    let (n0, i0) = graded("stream", (0..shared.pairs).map(|_| stream.pair()));
    let mut rng = SplitMix(0x6b6f_6b65_5752_6879);
    let (n1, i1) = graded(
        "exponent gaps 0..=30",
        (0..1_000_000).map(|_| {
            let x = rng.with_exponent(31, 2046);
            let gap = rng.next() % 31;
            let ex = (x.to_bits() >> 52) & 0x7ff;
            (x, rng.with_exponent(ex - gap, ex - gap))
        }),
    );
    let (n2, i2) = graded(
        "near midpoints",
        near_midpoints(&mut rng, 200_000).into_iter(),
    );
    for (a, b, c) in triples(&mut rng, 100_000) {
        assert_eq!(hypot(a, b), c, "the exact triple ({a:e}, {b:e}, {c:e})");
        assert_eq!(hypot(-b, a), c, "the exact triple ({b:e}, {a:e}, {c:e})");
    }
    let total = n0 + n1 + n2 + 200_000;
    eprintln!(
        "hypot: {total} graded pairs, {} not correctly rounded ({:.3e}); the random ones {} ({:.3e})",
        i0 + i1 + i2,
        (i0 + i1 + i2) as f64 / total as f64,
        i0 + i1,
        (i0 + i1) as f64 / (n0 + n1) as f64
    );
    assert!(total >= 2_000_000);
}

/// IEEE 754's special cases, and no spurious overflow or underflow.
#[test]
fn hypot_keeps_ieee_s_special_cases() {
    let inf = f64::INFINITY;
    for v in [
        0.0,
        -0.0,
        1.0,
        -3.5,
        f64::MAX,
        f64::MIN_POSITIVE,
        5e-324,
        inf,
        -inf,
        f64::NAN,
    ] {
        assert_eq!(hypot(inf, v), inf, "hypot(inf, {v})");
        assert_eq!(hypot(v, -inf), inf, "hypot({v}, -inf)");
        if !v.is_infinite() {
            assert!(hypot(f64::NAN, v).is_nan(), "hypot(nan, {v})");
            assert!(hypot(v, -f64::NAN).is_nan(), "hypot({v}, -nan)");
        }
        if v.is_finite() {
            assert_eq!(hypot(v, 0.0).to_bits(), v.abs().to_bits(), "hypot({v}, 0)");
            assert_eq!(
                hypot(-0.0, v).to_bits(),
                v.abs().to_bits(),
                "hypot(-0, {v})"
            );
        }
    }
    assert_eq!(hypot(f64::MAX, f64::MAX), inf);
    assert_eq!(hypot(f64::MAX, 1.0), f64::MAX);
    // Operands whose squares are subnormal or 0, and subnormal operands.
    let tiny = [
        (1e-200, 1e-200),
        (3e-308, 4e-308),
        (f64::MIN_POSITIVE, f64::MIN_POSITIVE),
        (5e-324, 5e-324),
        (5e-324, 0.0),
        (1e-310, 2.5e-310),
        (f64::MIN_POSITIVE, 5e-324),
        (1e-300, 1e-308),
        (1e300, 1e-300),
        (1e308, 1e308),
        (f64::MAX / 2.0, f64::MAX / 2.0),
        (f64::MAX, f64::MAX / 4.0),
    ];
    graded("special", tiny.into_iter());
    let least = 5e-324;
    assert_eq!(hypot(3.0 * least, -4.0 * least), 5.0 * least);
}

#[test]
fn the_exact_reference_grades_rightly() {
    let one = 1.0f64;
    let next = f64::from_bits(one.to_bits() + 1);
    // √2 = 1.41421356237309504880...: 1.4142135623730951 (above it) is correctly rounded, the
    // double below it faithful, the one above that 1 ulp off.
    let s2 = 2f64.sqrt();
    assert_eq!(grade(1.0, 1.0, s2), Grade::Correct);
    assert_eq!(
        grade(1.0, 1.0, f64::from_bits(s2.to_bits() - 1)),
        Grade::Faithful
    );
    assert_eq!(
        grade(1.0, 1.0, f64::from_bits(s2.to_bits() + 1)),
        Grade::Off
    );
    assert_eq!(
        grade(1.0, 1.0, f64::from_bits(s2.to_bits() - 2)),
        Grade::Off
    );
    assert_eq!(grade(3.0, 4.0, 5.0), Grade::Correct);
    assert_eq!(
        grade(3.0, 4.0, f64::from_bits(5f64.to_bits() + 1)),
        Grade::Off
    );
    // hypot(1, 2^-27) is just above 1 by less than a quarter ulp: 1 is correct, the next faithful.
    assert_eq!(grade(1.0, 2f64.powi(-27), one), Grade::Correct);
    assert_eq!(grade(1.0, 2f64.powi(-27), next), Grade::Faithful);
    assert_eq!(grade(1.0, 2f64.powi(-26), one), Grade::Correct);
    assert_eq!(grade(f64::MAX, f64::MAX, f64::INFINITY), Grade::Correct);
    assert_eq!(grade(f64::MAX, 1.0, f64::INFINITY), Grade::Off);
    assert_eq!(grade(f64::MAX, 1.0, f64::MAX), Grade::Correct);
    assert_eq!(grade(0.0, -0.0, 0.0), Grade::Correct);
    assert_eq!(grade(0.0, -0.0, -0.0), Grade::Off);
    assert_eq!(grade(5e-324, 0.0, 5e-324), Grade::Correct);
}
