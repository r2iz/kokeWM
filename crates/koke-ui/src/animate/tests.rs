// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of [`crate::animate`] (m6-plan U5, appendix C's C-41-C-43): the springs' values, the
//! cap, the FLIP boxes, the tracks, the stages and the input components, as asserts and as
//! text goldens in `tests/golden/animate-*.txt` (`KOKE_UI_BLESS=1` writes them again; look
//! at the diff before keeping it).

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use koke_anim::{CubicBezier, Curve, Lut};
use koke_time::MonoTime;

use super::*;
use crate::layout::{UiRect, rect};
use crate::limits::MAX_SPRING;
use crate::motion::{
    Animation, BindTarget, Binding, BindingSource, InputComponent, MotionValue, Segment,
    SpringSpec, Stage, Track, Trigger,
};
use crate::scene::Look;
use crate::style::{Color, Vec2};

fn golden(name: &str, text: &str) {
    let path: PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests", "golden", name]
        .iter()
        .collect();
    if std::env::var_os("KOKE_UI_BLESS").is_some() {
        std::fs::write(&path, text).expect("the golden is written");
        return;
    }
    let want = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (KOKE_UI_BLESS=1 writes it)", path.display()));
    assert!(want == text, "{} differs:\n{text}", path.display());
}

const T0: MonoTime = MonoTime::from_since_origin(Duration::from_secs(1));

/// `ms` after [`T0`].
fn at(ms: f64) -> MonoTime {
    T0.checked_add(Duration::from_secs_f64(ms / 1000.0))
        .unwrap()
}

fn ms_of(t: MonoTime) -> f64 {
    t.saturating_duration_since(T0).as_secs_f64() * 1000.0
}

/// The first time `done` holds, to the ns (it is monotone).
fn first(done: impl Fn(MonoTime) -> bool) -> MonoTime {
    let (mut lo, mut hi) = (0u64, 100_000_000_000u64);
    assert!(done(T0.checked_add(Duration::from_nanos(hi)).unwrap()));
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if done(T0.checked_add(Duration::from_nanos(mid)).unwrap()) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    T0.checked_add(Duration::from_nanos(hi)).unwrap()
}

fn spring(spec: SpringSpec) -> Animation {
    Animation::Spring(spec)
}

const NAMED: [(&str, SpringSpec); 3] = [
    ("SMOOTH", SpringSpec::SMOOTH),
    ("SNAPPY", SpringSpec::SNAPPY),
    ("BOUNCY", SpringSpec::BOUNCY),
];

#[test]
fn spring_named_values() {
    assert_eq!(
        (
            SpringSpec::SMOOTH.response,
            SpringSpec::SMOOTH.damping_fraction
        ),
        (0.5, 1.0)
    );
    assert_eq!(
        (
            SpringSpec::SNAPPY.response,
            SpringSpec::SNAPPY.damping_fraction
        ),
        (0.5, 0.85)
    );
    assert_eq!(
        (
            SpringSpec::BOUNCY.response,
            SpringSpec::BOUNCY.damping_fraction
        ),
        (0.5, 0.7)
    );
}

#[test]
fn spring_specs_are_clamped() {
    let wild = SpringSpec {
        response: 100.0,
        damping_fraction: 0.0,
    };
    assert_eq!(
        wild.clamped(),
        SpringSpec {
            response: 5.0,
            damping_fraction: 0.1
        }
    );
    let nan = SpringSpec {
        response: f32::NAN,
        damping_fraction: f32::NAN,
    };
    assert_eq!(nan.clamped(), SpringSpec::SMOOTH);
    // A response of 0 moves as one of 0.05 s.
    let zero = Transition::new(
        &spring(SpringSpec {
            response: 0.0,
            damping_fraction: 1.0,
        }),
        0.0,
        0.0,
        100.0,
        T0,
        Precision::Px,
    );
    let fastest = Transition::new(
        &spring(SpringSpec {
            response: 0.05,
            damping_fraction: 1.0,
        }),
        0.0,
        0.0,
        100.0,
        T0,
        Precision::Px,
    );
    assert_eq!(zero.sample(at(10.0)), fastest.sample(at(10.0)));
}

/// The springs' golden: 0, half the landing time, the landing, right after an
/// interruption.
#[test]
fn spring_golden() {
    let mut text = String::new();
    for (name, spec) in NAMED {
        let s = Transition::new(&spring(spec), 0.0, 0.0, 100.0, T0, Precision::Px);
        assert!(!s.capped());
        let landed = first(|t| s.is_done(t));
        let before = at(ms_of(landed) - 1e-3);
        writeln!(
            text,
            "{name} (response {} s, damping fraction {}): 0 -> 100 px, lands at {:.3} ms",
            spec.response,
            spec.damping_fraction,
            ms_of(landed)
        )
        .unwrap();
        let half = at(ms_of(landed) / 2.0);
        for (label, t) in [("0", T0), ("half", half), ("landed", landed)] {
            writeln!(
                text,
                "  {label:>6} {:>9.3} ms: {:>9.4} px, {:>10.4} px/s",
                ms_of(t),
                s.sample(t),
                s.velocity(t)
            )
            .unwrap();
        }
        assert_eq!((s.sample(T0), s.velocity(T0)), (0.0, 0.0));
        assert_eq!((s.sample(landed), s.velocity(landed)), (100.0, 0.0));
        assert!((s.sample(before) - 100.0).abs() <= Precision::Px.step());
        assert!(s.sample(before) != 100.0, "it lands, not snaps early");

        // Interrupted at 100 ms, to 50: the value and the velocity go on.
        let cut = at(100.0);
        let (v, w) = (s.sample(cut), s.velocity(cut));
        let mut r = s.clone();
        r.retarget(&spring(spec), 50.0, cut, Precision::Px);
        assert!((r.sample(cut) - v).abs() < 1e-9);
        assert!((r.velocity(cut) - w).abs() < 1e-9);
        assert_eq!(r.target(), 50.0);
        let r_landed = first(|t| r.is_done(t));
        writeln!(
            text,
            "  interrupted at 100.000 ms to 50 px: {v:.4} px, {w:.4} px/s before; {:.4} px, {:.4} px/s after; {:.4} px at 116.000 ms; lands at {:.3} ms",
            r.sample(cut),
            r.velocity(cut),
            r.sample(at(116.0)),
            ms_of(r_landed)
        )
        .unwrap();
        assert_eq!(r.sample(r_landed), 50.0);
    }
    golden("animate-springs.txt", &text);
}

#[test]
fn spring_bouncy_overshoots_and_smooth_does_not() {
    let smooth = Transition::new(
        &spring(SpringSpec::SMOOTH),
        0.0,
        0.0,
        100.0,
        T0,
        Precision::Px,
    );
    let bouncy = Transition::new(
        &spring(SpringSpec::BOUNCY),
        0.0,
        0.0,
        100.0,
        T0,
        Precision::Px,
    );
    let most = |s: &Transition<f64>| {
        (0..2000)
            .map(|ms| s.sample(at(f64::from(ms))))
            .fold(f64::MIN, f64::max)
    };
    assert!(most(&smooth) <= 100.0);
    assert!(most(&bouncy) > 103.0);
}

#[test]
fn spring_lands_by_its_precision() {
    let opacity = Transition::new(
        &spring(SpringSpec::SMOOTH),
        0.0,
        0.0,
        1.0,
        T0,
        Precision::Fraction,
    );
    let px = Transition::new(
        &spring(SpringSpec::SMOOTH),
        0.0,
        0.0,
        1.0,
        T0,
        Precision::Px,
    );
    let (fine, coarse) = (first(|t| opacity.is_done(t)), first(|t| px.is_done(t)));
    assert!(fine > coarse);
    let before = at(ms_of(fine) - 1e-3);
    assert!((opacity.sample(before) - 1.0).abs() <= Precision::Fraction.step());
}

/// A spring that would move for longer than [`MAX_SPRING`] jumps to its target then.
#[test]
fn spring_cap_of_10_s() {
    let slow = SpringSpec {
        response: 5.0,
        damping_fraction: 0.1,
    };
    let s = Transition::new(&spring(slow), 0.0, 0.0, 1000.0, T0, Precision::Px);
    assert!(s.capped());
    let cap = T0.checked_add(MAX_SPRING).unwrap();
    let before = at(ms_of(cap) - 1e-6);
    assert!(!s.is_done(before));
    assert!(s.sample(before) != 1000.0);
    assert!(s.is_done(cap));
    assert_eq!((s.sample(cap), s.velocity(cap)), (1000.0, 0.0));
    assert_eq!(first(|t| s.is_done(t)), cap);
    for (_, spec) in NAMED {
        let s = Transition::new(&spring(spec), 0.0, 0.0, 1000.0, T0, Precision::Px);
        assert!(!s.capped());
    }
}

#[test]
fn spring_from_a_velocity_moves_on_first() {
    let s = Transition::new(
        &spring(SpringSpec::SMOOTH),
        0.0,
        500.0,
        0.0,
        T0,
        Precision::Px,
    );
    assert_eq!(s.velocity(T0), 500.0);
    assert!(s.sample(at(50.0)) > 0.0);
    assert!(!s.is_done(T0));
}

/// m7-plan 4.4 (CX1-2): a carry takes the curve's start slope out even at a velocity of zero
/// (`Anim::continuing`; a linear curve's start is not vertical, so the carry shows), where
/// `new` starts afresh (`Anim::new`); a spring takes the velocity either way.
#[test]
fn a_carry_goes_on_even_from_a_standstill() {
    let timed = Animation::Timed {
        duration_ms: 400,
        curve: Some(Curve::Linear),
    };
    let fresh = Transition::new(&timed, 0.25, 0.0, 1.0, T0, Precision::Scale);
    let carried = Transition::carry(&timed, 0.25, 0.0, 1.0, T0, Precision::Scale);
    let want = koke_anim::Anim::continuing(
        0.25,
        0.0,
        1.0,
        T0,
        Duration::from_millis(400),
        Curve::Linear,
    );
    for ms in [0.0, 10.0, 100.0, 250.0, 399.0, 400.0] {
        assert_eq!(
            carried.sample(at(ms)).to_bits(),
            want.sample(at(ms)).to_bits(),
            "{ms}"
        );
    }
    assert_ne!(fresh.velocity(at(10.0)), carried.velocity(at(10.0)));
    assert!(carried.is_done(at(400.0)) && !carried.is_done(at(399.0)));
    let springy = spring(SpringSpec::SMOOTH);
    assert_eq!(
        Transition::carry(&springy, 0.0, 300.0, 1.0, T0, Precision::Px),
        Transition::new(&springy, 0.0, 300.0, 1.0, T0, Precision::Px)
    );
    assert_eq!(
        Transition::carry(&Animation::None, 0.0, 300.0, 1.0, T0, Precision::Px),
        Transition::still(1.0)
    );
}

#[test]
fn none_is_at_once_and_jump_lands() {
    let s = Transition::new(&Animation::None, 0.0, 300.0, 100.0, T0, Precision::Px);
    assert_eq!((s.sample(T0), s.velocity(T0)), (100.0, 0.0));
    assert!(s.is_done(T0));
    let mut s = Transition::new(
        &spring(SpringSpec::BOUNCY),
        0.0,
        0.0,
        100.0,
        T0,
        Precision::Px,
    );
    s.jump();
    assert!(s.is_done(T0));
    assert_eq!(s.sample(T0), 100.0);
    assert_eq!(Transition::still(7.0).sample(at(5.0)), 7.0);
}

#[test]
fn timed_follows_its_curve_and_keeps_the_velocity_when_interrupted() {
    let timed = Animation::Timed {
        duration_ms: 250,
        curve: None,
    };
    let s = Transition::new(&timed, 0.0, 0.0, 100.0, T0, Precision::Px);
    assert_eq!(s.sample(at(125.0)), 50.0);
    assert!((s.velocity(at(125.0)) - 400.0).abs() < 1e-9);
    assert!(!s.is_done(at(249.0)));
    assert!(s.is_done(at(250.0)));
    assert_eq!(s.sample(at(250.0)), 100.0);
    let mut r = s.clone();
    r.retarget(&timed, 0.0, at(125.0), Precision::Px);
    assert!((r.sample(at(125.0)) - 50.0).abs() < 1e-9);
    assert!((r.velocity(at(125.0)) - 400.0).abs() < 1e-9);
    assert!(r.is_done(at(375.0)));
    assert_eq!(r.sample(at(375.0)), 0.0);
    // A spring interrupted by a timed animation hands its velocity on too.
    let mut s = Transition::new(
        &spring(SpringSpec::SMOOTH),
        0.0,
        0.0,
        100.0,
        T0,
        Precision::Px,
    );
    let w = s.velocity(at(50.0));
    s.retarget(&timed, 0.0, at(50.0), Precision::Px);
    assert!((s.velocity(at(50.0)) - w).abs() < 1e-9);
    // Durations past 5000 ms are clamped.
    let long = Animation::Timed {
        duration_ms: 60_000,
        curve: None,
    };
    let s = Transition::new(&long, 0.0, 0.0, 1.0, T0, Precision::Fraction);
    assert!(s.is_done(at(5000.0)));
}

fn frame(x: f64, y: f64, w: f64, h: f64) -> UiRect {
    rect(x, y, w, h)
}

fn show(r: UiRect) -> String {
    format!(
        "({:.4}, {:.4}, {:.4} x {:.4})",
        r.left(),
        r.top(),
        r.width(),
        r.height()
    )
}

/// FLIP's boxes: a move, an appearing node, a leaving one, an interruption.
#[test]
fn flip_golden() {
    let mut text = String::new();
    let snappy = spring(SpringSpec::SNAPPY);
    let (from, to) = (
        frame(10.0, 10.0, 100.0, 20.0),
        frame(60.0, 10.0, 150.0, 20.0),
    );
    let mut b = FlipBox::at(from);
    assert!(b.is_done(T0));
    assert_eq!(b.frame(T0), from);
    b.move_to(to, T0, &snappy);
    let landed = first(|t| b.is_done(t));
    writeln!(
        text,
        "moved {} -> {}, SNAPPY: lands at {:.3} ms",
        show(from),
        show(to),
        ms_of(landed)
    )
    .unwrap();
    let half = at(ms_of(landed) / 2.0);
    for (label, t) in [("0", T0), ("half", half), ("landed", landed)] {
        writeln!(
            text,
            "  {label:>6} {:>9.3} ms: {} opacity {:.4}",
            ms_of(t),
            show(b.frame(t)),
            b.opacity(t)
        )
        .unwrap();
    }
    assert_eq!(b.frame(T0), from);
    assert_eq!(b.frame(landed), to);
    assert_eq!(b.opacity(half), 1.0);

    // Laid out elsewhere again at 100 ms: from the box drawn then, with its velocity.
    let cut = at(100.0);
    let again = frame(0.0, 10.0, 100.0, 20.0);
    let drawn = b.frame(cut);
    let mut r = b.clone();
    r.move_to(again, cut, &snappy);
    assert_eq!(r.frame(cut), drawn);
    let next = at(101.0);
    let step = |f: &FlipBox| f.frame(next).left() - f.frame(cut).left();
    assert!((step(&r) - step(&b)).abs() < 0.05, "the velocity goes on");
    writeln!(
        text,
        "  moved again at 100.000 ms to {}: {} then, {} at 116.000 ms, lands at {:.3} ms",
        show(again),
        show(r.frame(cut)),
        show(r.frame(at(116.0))),
        ms_of(first(|t| r.is_done(t)))
    )
    .unwrap();

    // Appearing fades in from 0 in its box.
    let smooth = spring(SpringSpec::SMOOTH);
    let place = frame(10.0, 40.0, 30.0, 30.0);
    let a = FlipBox::appearing(place, T0, &smooth);
    let landed = first(|t| a.is_done(t));
    writeln!(
        text,
        "appearing {}, SMOOTH: lands at {:.3} ms",
        show(place),
        ms_of(landed)
    )
    .unwrap();
    let half = at(ms_of(landed) / 2.0);
    for (label, t) in [("0", T0), ("half", half), ("landed", landed)] {
        writeln!(
            text,
            "  {label:>6} {:>9.3} ms: {} opacity {:.4}",
            ms_of(t),
            show(a.frame(t)),
            a.opacity(t)
        )
        .unwrap();
    }
    assert_eq!(a.opacity(T0), 0.0);
    assert_eq!(a.opacity(landed), 1.0);
    assert!(!a.is_gone(landed));

    // Leaving while it moves: it stays in the box drawn then and fades out from where it is.
    let mut l = b.clone();
    l.leave(cut, &smooth);
    let kept = b.frame(cut);
    let gone = first(|t| l.is_gone(t));
    assert_eq!(l.frame(at(150.0)), kept);
    assert_eq!(l.opacity(cut), 1.0);
    assert!(!l.is_gone(cut));
    assert_eq!(l.opacity(gone), 0.0);
    writeln!(
        text,
        "leaving at 100.000 ms of the move: stays {}, opacity {:.4} at 200.000 ms, gone at {:.3} ms",
        show(kept),
        l.opacity(at(200.0)),
        ms_of(gone)
    )
    .unwrap();
    // And coming back: it fades in again and moves on.
    l.move_to(to, at(200.0), &smooth);
    assert!(!l.is_gone(at(5000.0)));
    assert_eq!(l.opacity(at(5000.0)), 1.0);
    assert_eq!(l.frame(at(5000.0)), to);
    golden("animate-flip.txt", &text);
}

/// C-23's CP-M6-0 case (J-4919's appendix-C gap): a node laid out again while it leaves goes
/// on from where its fade is (no jump of its opacity, nor of its drawn box) and fades in from
/// there, moving to its new box; it is gone at no time after.
#[test]
fn a_node_back_while_leaving_continues() {
    let smooth = spring(SpringSpec::SMOOTH);
    let (kept, to) = (
        frame(10.0, 10.0, 100.0, 20.0),
        frame(40.0, 10.0, 100.0, 20.0),
    );
    let mut b = FlipBox::at(kept);
    b.leave(T0, &smooth);
    let back = at(60.0);
    let faded = b.opacity(back);
    assert!(faded > 0.0 && faded < 1.0, "mid-fade: {faded}");
    b.move_to(to, back, &smooth);
    assert!(
        (b.opacity(back) - faded).abs() < 1e-9,
        "the fade goes on from {faded}, not {}",
        b.opacity(back)
    );
    assert_eq!(b.frame(back), kept, "from the box it stayed in");
    // Its velocity goes on (down) at first; then it fades in.
    let soon = at(400.0);
    assert!(b.opacity(soon) > faded, "it fades in from there");
    let landed = at(5000.0);
    assert!(b.is_done(landed));
    for t in [soon, landed] {
        assert!(!b.is_gone(t));
    }
    assert_eq!((b.opacity(landed), b.frame(landed)), (1.0, to));
}

#[test]
fn flip_boxes_never_go_negative_nor_past_opaque() {
    let bouncy = spring(SpringSpec::BOUNCY);
    let mut b = FlipBox::at(frame(0.0, 0.0, 10.0, 10.0));
    b.move_to(frame(0.0, 0.0, 0.0, 0.0), T0, &bouncy);
    let a = FlipBox::appearing(frame(0.0, 0.0, 10.0, 10.0), T0, &bouncy);
    for ms in 0..1500 {
        let t = at(f64::from(ms));
        let f = b.frame(t);
        assert!(f.width() >= 0.0 && f.height() >= 0.0);
        assert!((0.0..=1.0).contains(&a.opacity(t)));
    }
    // Without an animation, at once.
    let mut b = FlipBox::at(frame(0.0, 0.0, 10.0, 10.0));
    b.move_to(frame(5.0, 0.0, 10.0, 10.0), T0, &Animation::None);
    assert_eq!(b.frame(T0), frame(5.0, 0.0, 10.0, 10.0));
    assert!(b.is_done(T0));
    b.leave(T0, &Animation::None);
    assert!(b.is_gone(T0));
}

fn track(trigger: Trigger, segments: Vec<Segment>, repeat: Option<u32>) -> Track {
    Track {
        trigger,
        segments,
        repeat,
    }
}

fn segment(delay_ms: u32, duration_ms: u32, value: MotionValue) -> Segment {
    Segment {
        delay_ms,
        duration_ms,
        value,
        curve: None,
    }
}

fn show_value(v: MotionValue) -> String {
    match v {
        MotionValue::Offset(v) => format!("offset ({:.4}, {:.4})", v.x, v.y),
        MotionValue::Scale(v) => format!("scale ({:.4}, {:.4})", v.x, v.y),
        MotionValue::Rotation(r) => format!("rotation {r:.4}"),
        MotionValue::Opacity(o) => format!("opacity {o:.4}"),
        MotionValue::Tint(c) => format!("tint {:08X}", c.0),
    }
}

/// The tracks' golden: a hover track and its interruption, a sequence with waits, a jump and
/// two rounds, a tint.
#[test]
fn track_golden() {
    let mut text = String::new();
    let up = Vec2 { x: 1.15, y: 1.15 };
    let enter = track(
        Trigger::HoverEnter,
        vec![segment(0, 150, MotionValue::Scale(up))],
        None,
    );
    let a = TrackPlay::start(&enter, T0, None).unwrap();
    assert_eq!(a.kind(), MotionKind::Scale);
    writeln!(text, "hover enter: scale to 1.15 in 150 ms, linear").unwrap();
    for ms in [0.0, 75.0, 150.0, 300.0] {
        writeln!(text, "  {ms:>7.3} ms: {}", show_value(a.sample(at(ms)))).unwrap();
    }
    assert_eq!(a.sample(T0), MotionValue::Scale(Vec2 { x: 1.0, y: 1.0 }));
    assert!(!a.is_done(at(149.0)));
    assert!(a.is_done(at(150.0)));
    assert_eq!(a.sample(at(10_000.0)), MotionValue::Scale(up));

    // Hover leave at 75 ms: from the value and the velocity then.
    let one = Vec2 { x: 1.0, y: 1.0 };
    let leave = track(
        Trigger::HoverLeave,
        vec![segment(0, 150, MotionValue::Scale(one))],
        None,
    );
    let cut = at(75.0);
    let b = TrackPlay::start(&leave, cut, Some(&a)).unwrap();
    assert_eq!(b.sample(cut), a.sample(cut));
    let (va, vb) = (a.velocity(cut), b.velocity(cut));
    assert!((va.0[0] - vb.0[0]).abs() < 1e-9 && (va.0[1] - vb.0[1]).abs() < 1e-9);
    writeln!(text, "hover leave at 75 ms: scale to 1 in 150 ms").unwrap();
    for ms in [75.0, 80.0, 150.0, 225.0] {
        writeln!(text, "  {ms:>7.3} ms: {}", show_value(b.sample(at(ms)))).unwrap();
    }
    assert_eq!(b.sample(at(225.0)), MotionValue::Scale(one));

    // Waits, a jump and two rounds: 450 ms a round, the second from the trigger's value.
    let seq = track(
        Trigger::Click,
        vec![
            segment(100, 200, MotionValue::Opacity(0.2)),
            segment(0, 0, MotionValue::Opacity(1.0)),
            segment(50, 100, MotionValue::Opacity(0.5)),
        ],
        Some(2),
    );
    let before = TrackPlay::held(MotionValue::Opacity(0.8));
    let c = TrackPlay::start(&seq, T0, Some(&before)).unwrap();
    writeln!(
        text,
        "click: from 0.8, wait 100 + 200 to 0.2, jump to 1, wait 50 + 100 to 0.5, 2 rounds"
    )
    .unwrap();
    for ms in [
        0.0, 50.0, 100.0, 200.0, 299.0, 300.0, 325.0, 400.0, 450.0, 500.0, 650.0, 899.0, 900.0,
        1000.0,
    ] {
        writeln!(text, "  {ms:>7.3} ms: {}", show_value(c.sample(at(ms)))).unwrap();
    }
    assert_eq!(c.sample(at(50.0)), MotionValue::Opacity(0.8));
    assert_eq!(c.sample(at(300.0)), MotionValue::Opacity(1.0));
    assert_eq!(c.sample(at(500.0)), MotionValue::Opacity(0.8));
    assert!(!c.is_done(at(899.0)));
    assert!(c.is_done(at(900.0)));
    assert_eq!(c.sample(at(1000.0)), MotionValue::Opacity(0.5));

    // A tint moves in straight channels.
    let tint = track(
        Trigger::Appear,
        vec![segment(0, 100, MotionValue::Tint(Color(0xFF00_0080)))],
        None,
    );
    let d = TrackPlay::start(&tint, T0, None).unwrap();
    writeln!(text, "appear: tint to FF000080 in 100 ms").unwrap();
    for ms in [0.0, 50.0, 100.0] {
        writeln!(text, "  {ms:>7.3} ms: {}", show_value(d.sample(at(ms)))).unwrap();
    }
    assert_eq!(d.sample(T0), MotionValue::Tint(Color::WHITE));
    assert_eq!(d.sample(at(100.0)), MotionValue::Tint(Color(0xFF00_0080)));
    golden("animate-tracks.txt", &text);
}

#[test]
fn track_values_are_clamped_and_rounds_bounded() {
    // A curve past 1 does not take the opacity past 1.
    let over = Curve::CubicBezier(CubicBezier::new(0.3, 2.0, 0.6, 2.0).unwrap());
    let t = track(
        Trigger::Press,
        vec![Segment {
            curve: Some(over),
            ..segment(0, 100, MotionValue::Opacity(1.0))
        }],
        None,
    );
    let p = TrackPlay::start(&t, T0, Some(&TrackPlay::held(MotionValue::Opacity(0.5)))).unwrap();
    let mut most = 0.0f32;
    for ms in 0..=100 {
        let MotionValue::Opacity(o) = p.sample(at(f64::from(ms))) else {
            panic!("an opacity")
        };
        most = most.max(o);
    }
    assert_eq!(most, 1.0);
    // A big offset is clamped to 256.
    let far = track(
        Trigger::Press,
        vec![segment(0, 0, MotionValue::Offset(Vec2 { x: 1e6, y: -1e6 }))],
        None,
    );
    let f = TrackPlay::start(&far, T0, None).unwrap();
    assert_eq!(
        f.sample(T0),
        MotionValue::Offset(Vec2 {
            x: 256.0,
            y: -256.0
        })
    );
    // Rounds: none and 0 are one, past 16 are 16; waits past 5000 ms are 5000.
    let round = |repeat| {
        let t = track(
            Trigger::Press,
            vec![segment(9000, 0, MotionValue::Rotation(10.0))],
            repeat,
        );
        let p = TrackPlay::start(&t, T0, None).unwrap();
        first(|t| p.is_done(t))
    };
    assert_eq!(round(None), at(5000.0));
    assert_eq!(round(Some(0)), at(5000.0));
    assert_eq!(round(Some(100)), at(16.0 * 5000.0));
    // No segment: nothing plays.
    assert!(TrackPlay::start(&track(Trigger::Press, vec![], None), T0, None).is_none());
}

/// A table past 1 (the SDK's elastic easings, judgment-log 130) is followed as it is: a scale
/// from 0.9 to 1 goes past 1 mid-way and ends on 1. Only the property's range clamps it.
#[test]
fn a_table_past_one_takes_a_track_past_its_end_value() {
    let elastic = Curve::Lut(Lut::new(&[0.0, 1.5, 1.0]).unwrap());
    let t = track(
        Trigger::Release,
        vec![Segment {
            curve: Some(elastic),
            ..segment(0, 100, MotionValue::Scale(Vec2 { x: 1.0, y: 1.0 }))
        }],
        None,
    );
    let pressed = TrackPlay::held(MotionValue::Scale(Vec2 { x: 0.9, y: 0.9 }));
    let p = TrackPlay::start(&t, T0, Some(&pressed)).unwrap();
    let scale = |ms: f64| match p.sample(at(ms)) {
        MotionValue::Scale(v) => v,
        other => panic!("a scale, not {other:?}"),
    };
    let mid = scale(50.0);
    assert!(
        (mid.x - 1.05).abs() < 1e-6 && (mid.y - 1.05).abs() < 1e-6,
        "half-way: 0.9 + 0.1 * 1.5, not {mid:?}"
    );
    assert!((scale(25.0).x - 0.975).abs() < 1e-6);
    assert_eq!(scale(100.0), Vec2 { x: 1.0, y: 1.0 });
}

#[test]
fn track_after_a_wait_starts_still_and_a_held_track_holds() {
    let up = track(
        Trigger::HoverEnter,
        vec![segment(0, 100, MotionValue::Rotation(90.0))],
        None,
    );
    let a = TrackPlay::start(&up, T0, None).unwrap();
    let late = track(
        Trigger::HoverLeave,
        vec![segment(40, 100, MotionValue::Rotation(0.0))],
        None,
    );
    let b = TrackPlay::start(&late, at(50.0), Some(&a)).unwrap();
    assert_eq!(b.sample(at(50.0)), MotionValue::Rotation(45.0));
    assert_eq!(b.sample(at(89.0)), MotionValue::Rotation(45.0));
    assert_eq!(b.velocity(at(60.0)), Values([0.0; 4]));
    let held = a.held_at(at(50.0));
    assert!(held.is_done(at(50.0)));
    assert_eq!(held.sample(at(500.0)), MotionValue::Rotation(45.0));
    // A play of another property starts from the identity.
    let fade = track(
        Trigger::Press,
        vec![segment(0, 100, MotionValue::Opacity(0.0))],
        None,
    );
    let c = TrackPlay::start(&fade, at(50.0), Some(&a)).unwrap();
    assert_eq!(c.sample(at(50.0)), MotionValue::Opacity(1.0));
}

#[test]
fn overlay_adds_offsets_and_rotations_and_multiplies_the_rest() {
    let mut look = Look::of(
        &crate::resolved::Resolved::default(),
        frame(0.0, 0.0, 10.0, 10.0),
    );
    look.offset = Vec2 { x: 10.0, y: 0.0 };
    look.scale = Vec2 { x: 2.0, y: 2.0 };
    look.rotation = 3500.0;
    look.opacity = 0.5;
    MotionValue::Offset(Vec2 { x: 300.0, y: 5.0 }).overlay(&mut look);
    MotionValue::Scale(Vec2 { x: 3.0, y: 0.5 }).overlay(&mut look);
    MotionValue::Rotation(200.0).overlay(&mut look);
    MotionValue::Opacity(0.5).overlay(&mut look);
    MotionValue::Tint(Color(0x8080_8080)).overlay(&mut look);
    MotionValue::Tint(Color(0xFFFF_FF80)).overlay(&mut look);
    assert_eq!(look.offset, Vec2 { x: 256.0, y: 5.0 });
    assert_eq!(look.scale, Vec2 { x: 4.0, y: 1.0 });
    assert_eq!(look.rotation, 3600.0);
    assert_eq!(look.opacity, 0.25);
    assert_eq!(look.tint, Color(0x8080_8040));
    for kind in [
        MotionKind::Offset,
        MotionKind::Scale,
        MotionKind::Rotation,
        MotionKind::Opacity,
        MotionKind::Tint,
    ] {
        let before = look.clone();
        kind.identity().overlay(&mut look);
        assert_eq!(look, before, "{kind:?}'s identity changes nothing");
        assert_eq!(kind.identity().kind(), kind);
    }
}

/// The stages' table: each stage's value and slope.
#[test]
fn stage_table() {
    let stages = [
        (
            Stage::Map {
                in0: 0.0,
                in1: 100.0,
                out0: 0.0,
                out1: 1.0,
            },
            vec![-50.0, 0.0, 50.0, 100.0, 150.0],
        ),
        (
            Stage::Map {
                in0: 100.0,
                in1: 0.0,
                out0: -1.0,
                out1: 1.0,
            },
            vec![0.0, 50.0, 100.0],
        ),
        (
            Stage::Clamp {
                min: -1.0,
                max: 1.0,
            },
            vec![-2.0, -1.0, 0.0, 1.0, 2.0],
        ),
        (
            Stage::Rubber {
                min: 0.0,
                max: 100.0,
                range: 50.0,
            },
            vec![-100.0, -50.0, 0.0, 50.0, 100.0, 150.0, 200.0],
        ),
    ];
    let mut text = String::new();
    for (stage, xs) in &stages {
        writeln!(text, "{stage:?}").unwrap();
        for &x in xs {
            writeln!(
                text,
                "  {x:>8.3} -> {:>10.6}, slope {:.6}",
                stage.apply(x),
                stage.slope(x)
            )
            .unwrap();
            // The slope is the value's derivative (away from the kinks).
            let h = 1e-4;
            let kink = match *stage {
                Stage::Clamp { min, max } | Stage::Rubber { min, max, .. } => {
                    x == f64::from(min) || x == f64::from(max)
                }
                Stage::Map { .. } => false,
            };
            if !kink {
                let numeric = (stage.apply(x + h) - stage.apply(x - h)) / (2.0 * h);
                assert!((numeric - stage.slope(x)).abs() < 1e-6, "{stage:?} at {x}");
            }
        }
    }
    let rubber = Stage::Rubber {
        min: 0.0,
        max: 100.0,
        range: 50.0,
    };
    assert_eq!(rubber.apply(150.0), 125.0);
    assert_eq!(rubber.slope(150.0), 0.25);
    assert_eq!(rubber.apply(-50.0), -25.0);
    assert_eq!(rubber.slope(50.0), 1.0);
    let clamp = Stage::Clamp {
        min: -1.0,
        max: 1.0,
    };
    assert_eq!((clamp.apply(2.0), clamp.slope(2.0)), (1.0, 0.0));
    assert_eq!(clamp.slope(1.0), 1.0);
    // Stages a check would refuse do not panic: a clamp of min > max, a rubber of no range,
    // a map of in0 == in1.
    let odd = [
        Stage::Clamp {
            min: 1.0,
            max: -1.0,
        },
        Stage::Rubber {
            min: 0.0,
            max: 1.0,
            range: 0.0,
        },
        Stage::Map {
            in0: 1.0,
            in1: 1.0,
            out0: 0.0,
            out1: 5.0,
        },
    ];
    for stage in odd {
        for x in [-2.0, 0.5, 2.0] {
            assert!(
                stage.apply(x).is_finite() && stage.slope(x).is_finite(),
                "{stage:?} at {x}"
            );
        }
    }
    golden("animate-stages.txt", &text);
}

/// The components' (value, rate) table (C-43's CP-M6-0 row).
#[test]
fn component_table() {
    let input = Input {
        offset: [30.0, -10.0],
        velocity: [600.0, 0.0],
        angle: None,
    };
    let half = [60.0, 20.0];
    let read = |source, component| {
        let r = InputComponent::read(component, source, input, half);
        (r.value, r.rate)
    };
    use BindingSource::{Pointer, Press, WindowDrag, WindowResize};
    use InputComponent::{Length, Speed, VelocityX, VelocityY, X, Y};
    assert_eq!(read(Pointer, X), (0.5, 10.0));
    assert_eq!(read(Pointer, Y), (-0.5, 0.0));
    let length = 1000f64.sqrt();
    let (l, rate) = read(Pointer, Length);
    assert!((l - length).abs() < 1e-12 && (rate - 30.0 * 600.0 / length).abs() < 1e-9);
    for source in [Press, WindowDrag, WindowResize] {
        assert_eq!(read(source, X), (30.0, 600.0));
        assert_eq!(read(source, Y), (-10.0, 0.0));
    }
    for source in [Pointer, Press, WindowDrag, WindowResize] {
        assert_eq!(read(source, VelocityX), (600.0, 0.0));
        assert_eq!(read(source, VelocityY), (0.0, 0.0));
        assert_eq!(read(source, Speed), (600.0, 0.0));
    }
    // A box of no width: the pointer's X is 0.
    let flat = InputComponent::X.read(Pointer, input, [0.0, 20.0]);
    assert_eq!((flat.value, flat.rate), (0.0, 0.0));
    // At the origin the length has no direction: its rate is 0.
    let still = InputComponent::Length.read(Press, Input::default(), half);
    assert_eq!((still.value, still.rate), (0.0, 0.0));
}

#[test]
fn a_binding_drives_through_its_stages_and_releases_its_rate() {
    let binding = Binding {
        target: BindTarget::OffsetY,
        source: BindingSource::WindowDrag,
        component: InputComponent::Y,
        stages: vec![
            Stage::Map {
                in0: 0.0,
                in1: 100.0,
                out0: 0.0,
                out1: 20.0,
            },
            Stage::Rubber {
                min: 0.0,
                max: 10.0,
                range: 5.0,
            },
        ],
        mix_to: Color::TRANSPARENT,
        chase: Animation::None,
        spin_back: None,
    };
    let input = Input {
        offset: [0.0, 100.0],
        velocity: [0.0, 500.0],
        angle: None,
    };
    let r = binding.drive(input, [0.0, 0.0], 0.0);
    assert!((r.value - (10.0 + 5.0 * (1.0 - 1.0 / 3.0))).abs() < 1e-12);
    assert!((r.rate - 100.0 / 9.0).abs() < 1e-9);
    // Released: the spring starts at the value with the rate.
    let t = at(30.0);
    let back = r.release(0.0, t, SpringSpec::SMOOTH, binding.target.precision());
    assert_eq!((back.sample(t), back.velocity(t)), (r.value, r.rate));
    assert_eq!(back.target(), 0.0);
    // Cancelled: still.
    let back = r.cancel(0.0, t, SpringSpec::SMOOTH, binding.target.precision());
    assert_eq!((back.sample(t), back.velocity(t)), (r.value, 0.0));
    // Clamped to the target's range, where it has no rate.
    let opacity = Binding {
        target: BindTarget::Opacity,
        stages: vec![Stage::Map {
            in0: 0.0,
            in1: 10.0,
            out0: 0.0,
            out1: 1.0,
        }],
        ..binding.clone()
    };
    let r = opacity.drive(input, [0.0, 0.0], 0.0);
    assert_eq!((r.value, r.rate), (1.0, 0.0));
    assert_eq!(BindTarget::OffsetX.range(), (-256.0, 256.0));
    assert_eq!(BindTarget::Scale.range(), (0.0, 4.0));
    assert_eq!(BindTarget::Rotation.range(), (-3600.0, 3600.0));
    assert_eq!(BindTarget::FillMix.range(), (0.0, 1.0));
    assert_eq!(BindTarget::Rotation.precision(), Precision::Degrees);
    assert_eq!(BindTarget::ScaleX.precision(), Precision::Scale);
    assert_eq!(BindTarget::ColorMix.precision(), Precision::Fraction);
    assert_eq!(BindTarget::OffsetY.precision(), Precision::Px);
}

#[test]
fn velocity_is_the_least_squares_slope_of_the_window() {
    let mut v = Velocity::new();
    assert_eq!(v.at(T0), [0.0, 0.0]);
    assert_eq!(v.still_from(), None);
    for i in 0..=10 {
        let ms = f64::from(i) * 10.0;
        v.push(at(ms), [10.0 * f64::from(i), 5.0]);
    }
    let [x, y] = v.at(at(100.0));
    assert!((x - 1000.0).abs() < 1e-6 && y.abs() < 1e-6);
    assert_eq!(v.still_from(), Some(at(200.0)));
    // Only the samples within 100 ms count; none left is 0.
    assert_eq!(v.at(at(200.0)), [0.0, 0.0]);
    let [x, _] = v.at(at(195.0));
    assert_eq!(x, 0.0, "one sample is no velocity");
    // A sample older than the newest is dropped.
    v.push(at(50.0), [0.0, 0.0]);
    let [x, _] = v.at(at(100.0));
    assert!((x - 1000.0).abs() < 1e-6);
    // Clamped to 20,000 px/s on each axis.
    let mut fast = Velocity::new();
    fast.push(at(0.0), [0.0, 0.0]);
    fast.push(at(10.0), [1000.0, -1000.0]);
    assert_eq!(fast.at(at(10.0)), [20_000.0, -20_000.0]);
}

/// GR-02 (judgment-log 145.6): an input held still, its position pushed on unchanged (as the
/// app's loop pushes a held grab's), is still once its last move left the window, though
/// its samples go on; the held samples weigh in its velocity as before.
#[test]
fn a_held_input_is_still_once_its_last_move_left_the_window() {
    use crate::limits::VELOCITY_WINDOW;
    let window = |t: MonoTime| t.checked_add(VELOCITY_WINDOW).unwrap();
    let mut v = Velocity::new();
    v.push(at(0.0), [0.0, 0.0]);
    assert_eq!(v.still_from(), Some(window(at(0.0))), "its first sample");
    v.push(at(10.0), [5.0, 0.0]);
    for i in 1..=20 {
        let ms = 10.0 + 16.0 * f64::from(i);
        v.push(at(ms), [5.0, 0.0]);
        assert_eq!(v.still_from(), Some(window(at(10.0))), "held at {ms} ms");
        if i == 2 {
            // The least squares slope of (0, 0), (10, 5), (26, 5) and (42, 5) (ms, px) at
            // 42 ms: 0.0975 px s over 0.001019 s².
            let [x, y] = v.at(at(42.0));
            assert!((x - 0.0975 / 0.001019).abs() < 1e-3 && y == 0.0, "{x} {y}");
        }
    }
    assert_eq!(v.at(at(330.0)), [0.0, 0.0], "still");
    v.push(at(346.0), [8.0, 0.0]);
    assert_eq!(v.still_from(), Some(window(at(346.0))), "it moves again");
}

/// GR-02: past its still time a held input's velocity is 0 exactly, its window holding only
/// samples of one position (their least squares would read a rounding of it: a logical
/// position at scale 1.5, read at loops of uneven times).
#[test]
fn a_held_inputs_velocity_is_0_exactly_once_still() {
    let x = 1280.0 / 1.5;
    let mut v = Velocity::new();
    v.push(at(0.0), [x - 50.0, 0.0]);
    v.push(at(10.0), [x, 0.0]);
    let mut ms = 10.0;
    let gaps = [16.0, 17.0, 15.0, 16.0, 18.0, 14.0, 16.0, 17.0];
    for gap in gaps.iter().cycle().take(40) {
        ms += gap;
        v.push(at(ms), [x, 0.0]);
        if ms > 112.0 {
            assert_eq!(v.at(at(ms)), [0.0, 0.0], "still at {ms} ms");
        }
    }
}
