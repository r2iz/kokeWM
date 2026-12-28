// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the windows' look as fx animates it, sampled at the frames' targets (ADR-006
//! decisions 6–8, ADR-027 decisions 1, 7, 10), on both paths (`fx::both_paths`: J-6280).

use std::time::Duration;

use koke_anim::{Curve, WobblyParams};
use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_time::MonoTime;

use super::both_paths::{Driven, driven, on_both_paths};
use super::{
    EffectKind, EffectParams, Fx, InPlace, Said, SurfaceKey, TransitionChoice, TransitionDefaults,
    TransitionSpec, Trigger, VisualState,
};
use crate::input::OutputId;
use crate::wm::WindowId;

const LEFT: OutputId = OutputId(1);
const RIGHT: OutputId = OutputId(2);

fn window(index: u32) -> WindowId {
    WindowId::from_parts(index, 0)
}

fn at_ms(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs(1000) + Duration::from_millis(ms))
}

fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

fn rest() -> Rect<f64, GlobalLogical> {
    Rect::new(
        Point::new(100.0, 50.0),
        Size::new(400.0, 300.0).expect("a size"),
    )
    .expect("a rectangle")
}

fn spec(effect: EffectKind, ms: u64, curve: Curve) -> TransitionSpec {
    TransitionSpec {
        effect,
        duration: Duration::from_millis(ms),
        curve,
        params: None,
    }
}

fn fade(ms: u64) -> TransitionChoice {
    TransitionChoice::Animate(spec(EffectKind::Fade, ms, Curve::wf_linear()))
}

fn zoom(ms: u64) -> TransitionChoice {
    TransitionChoice::Animate(TransitionSpec {
        params: Some(EffectParams::Zoom { from_scale: 0.5 }),
        ..spec(EffectKind::Zoom, ms, Curve::wf_circle())
    })
}

/// One frame of `output` at `target` that draws window `id`.
fn frame(fx: &mut Fx, output: OutputId, id: WindowId, target: MonoTime) -> VisualState {
    fx.begin_frame(output, target);
    fx.sample(output, id, rest(), target)
}

/// A quiet desktop: some frame long ago, nothing since (the tests' grabs hand Wayfire's
/// springs).
fn quiet_desktop() -> Driven {
    let mut fx = Fx::new();
    fx.begin_frame(LEFT, at_ms(0));
    driven(fx, rest())
}

on_both_paths! {
#[test]
fn an_animation_started_on_a_quiet_desktop_does_not_end_on_its_first_frame() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.show(window(1), &zoom(400), now);

    let first = frame(&mut fx, LEFT, window(1), after(now, 7));

    assert!(!first.is_identity(), "{first:?}");
    assert!(first.alpha > 0.0 && first.alpha < 1.0, "{first:?}");
    assert!(first.drawn.width() < rest().width(), "{first:?}");
    assert!(fx.needs_frame(LEFT));
}
}

on_both_paths! {
#[test]
fn a_jump_puts_every_animation_at_its_end() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.show(window(1), &zoom(400), now);
    fx.hide(window(2), &fade(400), now);
    fx.grab(
        window(3),
        &crate::fx::SimulationChoice::BuiltIn(WobblyParams::WAYFIRE),
        rest(),
        Scale120::ONE,
        Point::new(110.0, 60.0),
        now,
    );
    let dragged = Rect::new(Point::new(300.0, 200.0), rest().size()).expect("a rectangle");
    fx.drag_to(window(3), dragged, Scale120::ONE, after(now, 5));
    assert!(!frame(&mut fx, LEFT, window(1), after(now, 7)).is_identity());

    // More than `MAX_SIM_ADVANCE` without a frame: the outputs were off.
    let back = after(now, 7 + 300);
    let shown = frame(&mut fx, LEFT, window(1), back);

    assert!(shown.is_identity(), "{shown:?}");
    assert!(
        !fx.vanishing(window(2), back),
        "the hidden window's transition ended"
    );
    let wobbly = fx.sample(LEFT, window(3), rest(), back);
    assert!(wobbly.mesh.is_none(), "the wobbly window rests: {wobbly:?}");
    assert!(!fx.needs_frame(LEFT));
}
}

on_both_paths! {
#[test]
fn a_wake_jumps_however_short_the_gap() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.show(window(1), &fade(400), now);
    assert!(!frame(&mut fx, LEFT, window(1), after(now, 7)).is_identity());

    fx.woke();

    assert!(frame(&mut fx, LEFT, window(1), after(now, 14)).is_identity());
    assert!(!fx.needs_frame(LEFT));
}
}

on_both_paths! {
#[test]
fn frames_are_needed_until_the_frame_that_draws_the_end() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.show(window(1), &fade(100), now);

    let mut drawn = Vec::new();
    for k in 1..=10 {
        let look = frame(&mut fx, LEFT, window(1), after(now, 16 * k));
        drawn.push((look.alpha, fx.needs_frame(LEFT)));
    }

    // 16 · 6 = 96 ms is before the end, 16 · 7 = 112 ms after it.
    let expected: Vec<(f64, bool)> = (1..=10)
        .map(|k| {
            let alpha = (16.0 * k as f64 / 100.0).min(1.0);
            (alpha, k <= 6)
        })
        .collect();
    for ((alpha, needs), (want_alpha, want_needs)) in drawn.iter().zip(&expected) {
        assert!((alpha - want_alpha).abs() < 1e-9, "{drawn:?}");
        assert_eq!(needs, want_needs, "{drawn:?}");
    }
}
}

on_both_paths! {
#[test]
fn an_output_that_does_not_draw_the_window_needs_no_frame_for_it() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.show(window(1), &fade(100), now);

    frame(&mut fx, LEFT, window(1), after(now, 7));
    fx.begin_frame(RIGHT, after(now, 8));

    assert!(fx.needs_frame(LEFT));
    assert!(!fx.needs_frame(RIGHT));
}
}

on_both_paths! {
#[test]
fn outputs_sample_the_same_look_in_any_order() {
    let run = |order: [(OutputId, u64); 2]| {
        let mut fx = quiet_desktop();
        let now = at_ms(10_000);
        fx.show(window(1), &zoom(400), now);
        fx.grab(
            window(2),
            &crate::fx::SimulationChoice::BuiltIn(WobblyParams::WAYFIRE),
            rest(),
            Scale120::ONE,
            Point::new(110.0, 60.0),
            now,
        );
        let dragged = Rect::new(Point::new(180.0, 90.0), rest().size()).expect("a rectangle");
        fx.drag_to(window(2), dragged, Scale120::ONE, after(now, 3));
        for ms in (7..=385).step_by(7) {
            frame(&mut fx, LEFT, window(1), after(now, ms));
        }
        // The left output's frame (at 395 ms) is before the end, the right one's after it.
        let mut looks = Vec::new();
        for (output, ms) in order {
            let target = after(now, ms);
            fx.begin_frame(output, target);
            let a = fx.sample(output, window(1), rest(), target);
            let b = fx.sample(output, window(2), rest(), target);
            looks.push((output, a, b));
        }
        looks.sort_by_key(|(output, _, _)| *output);
        looks
    };

    let left_first = run([(LEFT, 395), (RIGHT, 403)]);
    let right_first = run([(RIGHT, 403), (LEFT, 395)]);

    assert_eq!(left_first, right_first);
    assert!(!left_first[0].1.is_identity(), "{left_first:?}");
    assert!(left_first[1].1.is_identity(), "{left_first:?}");
}
}

on_both_paths! {
#[test]
fn a_new_transition_goes_on_from_the_motion_of_the_one_before() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.show(window(1), &fade(300), now);
    let at = after(now, 100);
    let before = frame(&mut fx, LEFT, window(1), at).alpha;

    fx.hide(window(1), &fade(300), at);

    let same = fx.sample(LEFT, window(1), rest(), at).alpha;
    assert!((same - before).abs() < 1e-9, "{same} vs {before}");
    // The fade in went up at 1/0.3 a second, and the fade out starts with that velocity.
    let next = frame(&mut fx, LEFT, window(1), after(at, 1)).alpha;
    let rate = (next - same) / 0.001;
    assert!((rate - 1.0 / 0.3).abs() < 0.05, "{rate}");
    frame(&mut fx, LEFT, window(1), after(at, 150));
    let end = frame(&mut fx, LEFT, window(1), after(at, 300));
    assert_eq!(end.alpha, 0.0);
    assert!(!fx.vanishing(window(1), after(at, 300)));
}
}

/// The fade in of 300 ms shown at `now`, which the right output has drawn at +120 ms: the
/// simulation is there (ADR-006 decision 8).
fn shown_and_drawn_ahead(now: MonoTime) -> Driven {
    let mut fx = quiet_desktop();
    fx.show(window(1), &fade(300), now);
    frame(&mut fx, RIGHT, window(1), after(now, 120));
    fx
}

fn assert_close(got: f64, want: f64) {
    assert!((got - want).abs() < 1e-9, "{got} vs {want}");
}

on_both_paths! {
#[test]
fn retarget_keeps_the_old_look_before_its_effective_time() {
    let now = at_ms(10_000);
    let mut fx = shown_and_drawn_ahead(now);

    // Hidden at +110: it takes effect at the simulation's +120.
    fx.hide(window(1), &fade(300), after(now, 110));

    let before = after(now, 115);
    assert!(fx.vanishing(window(1), before), "it was shown there");
    let left = frame(&mut fx, LEFT, window(1), before);
    assert_close(left.alpha, 115.0 / 300.0);
    assert!(fx.needs_frame(LEFT));
}
}

on_both_paths! {
#[test]
fn at_once_keeps_the_old_look_before_its_effective_time() {
    let now = at_ms(10_000);
    let mut fx = shown_and_drawn_ahead(now);

    fx.hide(window(1), &TransitionChoice::AtOnce, after(now, 110));

    let before = after(now, 115);
    assert!(fx.vanishing(window(1), before), "it was shown there");
    let left = frame(&mut fx, LEFT, window(1), before);
    assert_close(left.alpha, 115.0 / 300.0);
    let at = after(now, 120);
    assert!(!fx.vanishing(window(1), at), "hidden at once from there");
    assert!(frame(&mut fx, LEFT, window(1), at).is_identity());
    assert!(!fx.needs_frame(LEFT));
}
}

on_both_paths! {
#[test]
fn each_output_sees_a_change_from_its_first_target_at_or_after_its_time() {
    let now = at_ms(10_000);
    // The same changes told at the simulation's time, with no output ahead.
    let mut told_at_s = quiet_desktop();
    told_at_s.show(window(1), &fade(300), now);
    frame(&mut told_at_s, LEFT, window(1), after(now, 100));
    told_at_s.hide(window(1), &fade(300), after(now, 120));
    let mut fx = shown_and_drawn_ahead(now);

    fx.hide(window(1), &fade(300), after(now, 110));

    assert_close(
        frame(&mut fx, LEFT, window(1), after(now, 115)).alpha,
        115.0 / 300.0,
    );
    for ms in [120, 121, 127, 200, 419] {
        let target = after(now, ms);
        let got = frame(&mut fx, LEFT, window(1), target);
        let want = frame(&mut told_at_s, LEFT, window(1), target);
        assert_eq!(got, want, "+{ms} ms");
        assert!(fx.vanishing(window(1), target), "+{ms} ms");
    }
    // The value at the change's time goes on, and so does the velocity of the fade in.
    let at = frame(&mut fx, RIGHT, window(1), after(now, 120)).alpha;
    let next = frame(&mut fx, RIGHT, window(1), after(now, 121)).alpha;
    assert_close(at, 0.4);
    assert!(
        ((next - at) / 0.001 - 1.0 / 0.3).abs() < 0.05,
        "{at} → {next}"
    );
    assert!(!fx.vanishing(window(1), after(now, 420)));
}
}

/// Window 1 is shown, or hidden, by `choice` at `at`.
fn change(fx: &mut Driven, shows: bool, choice: &TransitionChoice, at: MonoTime) {
    match shows {
        true => fx.show(window(1), choice, at),
        false => fx.hide(window(1), choice, at),
    }
}

on_both_paths! {
/// A window that rests changes again (a restore soon after a minimize, a minimize soon after an
/// opening) as the right output's latest frame lies past the left's next one: that one, before
/// the change, draws the window as it was and asks for the frame that sees it change. The change
/// starts when it would without it.
#[test]
fn a_frame_before_a_change_asks_for_the_one_that_sees_it() {
    let now = at_ms(10_000);
    let cases = [true, false].map(|shows| {
        [fade(300), TransitionChoice::AtOnce].map(|again| (shows, again))
    });
    for (shows, again) in cases.into_iter().flatten() {
        let what = format!("shows {shows}, {again:?}");
        let changed_again_at = |ms| {
            let mut fx = quiet_desktop();
            change(&mut fx, !shows, &fade(100), now);
            frame(&mut fx, LEFT, window(1), after(now, 112));
            frame(&mut fx, RIGHT, window(1), after(now, 133));
            let rests = !fx.needs_frame(LEFT) && !fx.needs_frame(RIGHT);
            assert!(rests, "{what}");
            change(&mut fx, shows, &again, after(now, ms));
            fx
        };
        let mut fx = changed_again_at(120);

        let before = frame(&mut fx, LEFT, window(1), after(now, 128));
        assert_close(before.alpha, if shows { 0.0 } else { 1.0 });
        assert!(fx.needs_frame(LEFT), "{what}");

        let mut told_then = changed_again_at(133);
        for ms in [144, 250, 432, 433] {
            let target = after(now, ms);
            let got = frame(&mut fx, LEFT, window(1), target);
            let want = frame(&mut told_then, LEFT, window(1), target);
            assert_eq!(got, want, "+{ms} ms: {what}");
            let moves = ms < 433 && !matches!(again, TransitionChoice::AtOnce);
            assert_eq!(fx.needs_frame(LEFT), moves, "+{ms} ms: {what}");
            let vanishes = fx.vanishing(window(1), target);
            assert_eq!(vanishes, moves && !shows, "+{ms} ms: {what}");
        }
    }
}
}

on_both_paths! {
/// The first change of a window (it opens) told the same way: a frame before it draws the window
/// as it starts, and asks for the next.
#[test]
fn a_frame_before_a_first_change_sees_its_start() {
    let now = at_ms(10_000);
    let mut fx = quiet_desktop();
    fx.begin_frame(RIGHT, after(now, 33));
    fx.begin_frame(RIGHT, after(now, 133));
    fx.show(window(1), &fade(300), after(now, 120));

    for (ms, alpha) in [(128, 0.0), (133, 0.0), (163, 0.1), (433, 1.0)] {
        let look = frame(&mut fx, LEFT, window(1), after(now, ms));
        assert_close(look.alpha, alpha);
        assert_eq!(fx.needs_frame(LEFT), ms < 433, "+{ms} ms");
    }
}
}

on_both_paths! {
/// An output that shows nothing of a window waits for no more of its change than the start.
#[test]
fn an_output_without_the_window_needs_no_frame_once_its_change_started() {
    let now = at_ms(10_000);
    let mut fx = quiet_desktop();
    fx.show(window(1), &fade(100), now);
    frame(&mut fx, RIGHT, window(1), after(now, 133));
    fx.hide(window(1), &fade(300), after(now, 120));

    for (ms, needs) in [(128, true), (133, false), (144, false)] {
        fx.begin_frame(LEFT, after(now, ms));
        assert_eq!(fx.needs_frame(LEFT), needs, "+{ms} ms");
    }
}
}

on_both_paths! {
#[test]
fn a_window_changed_again_and_again_keeps_only_the_steps_a_frame_can_see() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let id = window(1);
    for k in 0..200u64 {
        let at = after(now, 8 * k);
        if k % 2 == 0 {
            fx.show(id, &fade(300), at);
        } else {
            fx.hide(id, &fade(300), at);
        }
        frame(&mut fx, LEFT, id, after(at, 4));
    }

    let steps = fx.transitions.get(&id).map_or(0, |t| t.steps.len());
    // A frame samples at most `MAX_SIM_ADVANCE` (250 ms) before the simulation: the steps
    // of the last 250 ms, one every 8 ms, and the one before them.
    assert!(steps <= 250 / 8 + 2, "{steps} steps");
    // The last change, at +1592 ms, ends at +1892 ms; frames sample there for 250 ms more.
    for ms in (1700..=2100).step_by(100) {
        fx.begin_frame(LEFT, after(now, ms));
    }
    assert_eq!(fx.transitions.get(&id).map(|t| t.steps.len()), Some(1));
    fx.begin_frame(LEFT, after(now, 2142));
    assert!(!fx.transitions.contains_key(&id), "the transition is over");
}
}

on_both_paths! {
#[test]
fn a_window_hidden_at_once_and_shown_again_is_not_drawn_before_it_shows() {
    let now = at_ms(10_000);
    let mut fx = quiet_desktop();
    fx.show(window(1), &fade(300), now);
    frame(&mut fx, LEFT, window(1), after(now, 10));
    fx.hide(window(1), &TransitionChoice::AtOnce, after(now, 20));

    fx.show(window(1), &fade(300), after(now, 40));

    let between = frame(&mut fx, RIGHT, window(1), after(now, 30));
    assert_close(between.alpha, 0.0);
}
}

on_both_paths! {
#[test]
fn a_window_shown_last_is_not_drawn_on_the_way_out_once_hidden_without_fx() {
    let now = at_ms(10_000);
    let mut fx = quiet_desktop();
    fx.show(window(1), &fade(300), now);
    fx.hide(window(1), &fade(300), after(now, 50));
    fx.show(window(1), &fade(300), after(now, 100));

    // The window manager hides it without telling fx (a group switch).
    for ms in [20, 70] {
        assert!(!fx.vanishing(window(1), after(now, ms)), "+{ms} ms");
    }
}
}

on_both_paths! {
#[test]
fn a_hidden_window_is_drawn_until_its_transition_ends() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.hide(window(1), &fade(100), now);

    assert!(fx.vanishing(window(1), after(now, 50)));
    let halfway = frame(&mut fx, LEFT, window(1), after(now, 50));
    assert!((halfway.alpha - 0.5).abs() < 1e-9, "{halfway:?}");
    assert!(!fx.vanishing(window(1), after(now, 100)));
    assert!(!fx.vanishing(window(2), after(now, 50)), "nothing hides it");
}
}

on_both_paths! {
#[test]
fn at_once_ends_the_transition_there() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.show(window(1), &zoom(400), now);
    assert!(!frame(&mut fx, LEFT, window(1), after(now, 7)).is_identity());

    fx.show(window(1), &TransitionChoice::AtOnce, after(now, 8));

    assert!(frame(&mut fx, LEFT, window(1), after(now, 14)).is_identity());
    assert!(!fx.needs_frame(LEFT));
    fx.hide(window(1), &TransitionChoice::AtOnce, after(now, 15));
    assert!(!fx.vanishing(window(1), after(now, 16)));
}
}

on_both_paths! {
#[test]
fn a_forgotten_window_has_no_look() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.hide(window(1), &fade(100), now);

    fx.forget(window(1));

    assert!(!fx.vanishing(window(1), after(now, 50)));
    assert!(frame(&mut fx, LEFT, window(1), after(now, 50)).is_identity());
}
}

on_both_paths! {
#[test]
fn a_released_wobbly_window_needs_frames_until_it_rests() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let id = window(1);
    fx.grab(id, &crate::fx::SimulationChoice::BuiltIn(WobblyParams::WAYFIRE), rest(), Scale120::ONE, Point::new(110.0, 60.0), now);
    let moved = Rect::new(Point::new(400.0, 250.0), rest().size()).expect("a rectangle");
    fx.drag_to(id, moved, Scale120::ONE, after(now, 30));
    fx.release(id, after(now, 31));

    let refresh = Duration::from_nanos(6_944_444);
    let mut target = now;
    let mut frames = 0;
    let first = loop {
        target = target.checked_add(refresh).expect("a time");
        fx.begin_frame(LEFT, target);
        let look = fx.sample(LEFT, id, moved, target);
        frames += 1;
        if frames == 1 {
            assert!(look.mesh.is_some(), "it wobbles: {look:?}");
            assert!(!look.is_identity());
        }
        if !fx.needs_frame(LEFT) {
            break look;
        }
        assert!(frames < 144 * 4, "it rests within 3 s of the release");
    };

    assert!(first.is_identity(), "{first:?}");
    assert_eq!(first.drawn, moved);
}
}

on_both_paths! {
/// S3-5: a wobbly window is under way while held and until its last frame saw it rest, not
/// after, though fx keeps its mesh until a later frame (what kokewm logs at a device loss).
#[test]
fn a_wobbly_window_is_under_way_until_it_rests() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let id = window(1);
    fx.grab(id, &crate::fx::SimulationChoice::BuiltIn(WobblyParams::WAYFIRE), rest(), Scale120::ONE, Point::new(110.0, 60.0), now);
    assert_eq!(fx.under_way().wobbling, 1, "held");
    let moved = Rect::new(Point::new(400.0, 250.0), rest().size()).expect("a rectangle");
    fx.drag_to(id, moved, Scale120::ONE, after(now, 30));
    fx.release(id, after(now, 31));
    assert_eq!(fx.under_way().wobbling, 1, "let go, in motion");

    let refresh = Duration::from_nanos(6_944_444);
    let mut target = after(now, 31);
    for _ in 0..144 * 4 {
        target = target.checked_add(refresh).expect("a time");
        fx.begin_frame(LEFT, target);
        let _ = fx.sample(LEFT, id, moved, target);
        if !fx.needs_frame(LEFT) {
            break;
        }
    }
    assert!(!fx.needs_frame(LEFT), "it came to rest");
    assert!(fx.wobbles(id), "its mesh is kept until a later frame");
    assert_eq!(fx.under_way().wobbling, 0, "at rest, not under way");
}
}

on_both_paths! {
/// Outputs whose frames straddle the moment a released wobbly window comes to rest see it
/// the same whichever draws first: the frame behind the simulation still sees the mesh it
/// had there (ADR-006 decision 7; CP-M4-2 K2-2).
#[test]
fn outputs_sample_a_wobbly_window_coming_to_rest_the_same_in_any_order() {
    let refresh = Duration::from_nanos(6_944_444);
    let id = window(1);
    let now = at_ms(10_000);
    let moved = Rect::new(Point::new(400.0, 250.0), rest().size()).expect("a rectangle");
    let released = || {
        let mut fx = quiet_desktop();
        fx.grab(id, &crate::fx::SimulationChoice::BuiltIn(WobblyParams::WAYFIRE), rest(), Scale120::ONE, Point::new(110.0, 60.0), now);
        fx.drag_to(id, moved, Scale120::ONE, after(now, 30));
        fx.release(id, after(now, 31));
        fx
    };
    let next = |t: MonoTime| t.checked_add(refresh).expect("a time");

    // The last frame that draws the mesh, on one output alone.
    let mut probe = released();
    let (mut last, mut target) = (now, next(now));
    loop {
        probe.begin_frame(LEFT, target);
        if probe.sample(LEFT, id, moved, target).mesh.is_none() {
            break;
        }
        (last, target) = (target, next(target));
        assert!(target < after(now, 3000), "it rests within 3 s");
    }
    let behind = last.checked_add(Duration::from_nanos(1)).expect("a time");

    let run = |order: [(OutputId, MonoTime); 2]| {
        let mut fx = released();
        let mut t = next(now);
        while t < last {
            fx.begin_frame(LEFT, t);
            fx.sample(LEFT, id, moved, t);
            t = next(t);
        }
        let mut looks = Vec::new();
        for (output, at) in order {
            fx.begin_frame(output, at);
            looks.push((output, fx.sample(output, id, moved, at)));
        }
        looks.sort_by_key(|(output, _)| *output);
        let needs = [fx.needs_frame(LEFT), fx.needs_frame(RIGHT)];
        (looks, needs)
    };

    let ahead_first = run([(LEFT, target), (RIGHT, behind)]);
    let behind_first = run([(RIGHT, behind), (LEFT, target)]);

    assert_eq!(ahead_first, behind_first);
    assert!(
        behind_first.0[1].1.mesh.is_some(),
        "the frame behind sees the mesh: {behind_first:?}"
    );
}
}

on_both_paths! {
#[test]
fn a_window_without_fx_is_the_identity() {
    let mut fx = Fx::new();
    let look = frame(&mut fx, LEFT, window(1), at_ms(0));

    assert!(look.is_identity());
    assert_eq!(look.drawn, rest());
    assert_eq!(look.alpha, 1.0);
    assert!(!fx.needs_frame(LEFT));
}
}

on_both_paths! {
/// The rules of transitions (m4-plan 4.6, ADR-027 decision 10): the first source that says
/// something decides; unspecified goes on; an explicit none stops at once; nothing said is
/// kokeWM's configured default, none of which is at once.
#[test]
fn the_first_source_that_says_something_decides() {
    let command = spec(EffectKind::Fade, 100, Curve::wf_linear());
    let rule = spec(EffectKind::Zap, 200, Curve::wf_linear());
    let configured = spec(EffectKind::Zoom, 400, Curve::wf_circle());
    let animate = |s: &TransitionSpec| TransitionChoice::Animate(s.clone());
    let rows: [(&str, Vec<Said>, Option<&TransitionSpec>, TransitionChoice); 6] = [
        (
            "nothing said",
            vec![Said::Nothing, Said::Nothing],
            Some(&configured),
            animate(&configured),
        ),
        (
            "nothing said, configured at once",
            vec![Said::Nothing, Said::Nothing],
            None,
            TransitionChoice::AtOnce,
        ),
        (
            "an explicit none",
            vec![Said::AtOnce, Said::Animate(rule.clone())],
            Some(&configured),
            TransitionChoice::AtOnce,
        ),
        (
            "the command's",
            vec![Said::Animate(command.clone()), Said::Animate(rule.clone())],
            Some(&configured),
            animate(&command),
        ),
        (
            "a rule's",
            vec![Said::Nothing, Said::Animate(rule.clone())],
            Some(&configured),
            animate(&rule),
        ),
        (
            "a rule's none",
            vec![Said::Nothing, Said::AtOnce],
            Some(&configured),
            TransitionChoice::AtOnce,
        ),
    ];
    for (row, said, configured, expected) in rows {
        assert_eq!(
            TransitionChoice::choose(said, configured),
            expected,
            "{row}"
        );
    }
}
}

on_both_paths! {
/// kokeWM's configured defaults (m4-plan 4.6's third column, ADR-027 decision 10): Wayfire's
/// values, and at once for size states and snaps.
#[test]
fn wayfires_defaults_animate_what_wayfire_does() {
    let wf = TransitionDefaults::wayfire();
    let effect = |trigger| wf.of(trigger).map(|s| (s.effect, s.duration.as_millis()));

    assert_eq!(effect(Trigger::Open), Some((EffectKind::Zoom, 400)));
    assert_eq!(effect(Trigger::Close), Some((EffectKind::Zap, 250)));
    assert_eq!(
        effect(Trigger::Minimize),
        Some((EffectKind::Squeezimize, 500))
    );
    assert_eq!(effect(Trigger::GroupSwitch), Some((EffectKind::Slide, 300)));
    assert_eq!(effect(Trigger::State), None);
    assert_eq!(effect(Trigger::Snap), None);
    assert_eq!(
        wf.of(Trigger::GroupSwitch).and_then(|s| s.params),
        Some(EffectParams::Slide { gap_px: 20 })
    );
    let at_once = TransitionDefaults::AT_ONCE;
    for trigger in [
        Trigger::Open,
        Trigger::Close,
        Trigger::Minimize,
        Trigger::State,
        Trigger::GroupSwitch,
        Trigger::Snap,
    ] {
        assert_eq!(at_once.of(trigger), None, "{trigger:?}");
    }
}
}

on_both_paths! {
/// Until their own drawing (m4-plan E3, E8, E11), the effects other than the zoom and the zap
/// fade; the zoom grows from its `from_scale`.
#[test]
fn the_effects_drawn_later_fade_until_then() {
    let cases = [
        (EffectKind::Fade, None, 1.0),
        (
            EffectKind::Squeezimize,
            Some(EffectParams::Squeezimize { target: None }),
            1.0,
        ),
        (EffectKind::Slide, None, 1.0),
        (EffectKind::Crossfade, None, 1.0),
        (
            EffectKind::Zoom,
            Some(EffectParams::Zoom { from_scale: 0.5 }),
            0.75,
        ),
    ];
    for (effect, params, halfway_scale) in cases {
        let mut fx = quiet_desktop();
        let now = at_ms(10_000);
        let choice = TransitionChoice::Animate(TransitionSpec {
            params,
            ..spec(effect, 100, Curve::wf_linear())
        });
        fx.show(window(1), &choice, now);

        let look = frame(&mut fx, LEFT, window(1), after(now, 50));

        assert!((look.alpha - 0.5).abs() < 1e-9, "{effect:?}: {look:?}");
        let scale = look.drawn.width() / look.rest.width();
        assert!((scale - halfway_scale).abs() < 1e-9, "{effect:?}: {look:?}");
        let middle =
            |r: Rect<f64, GlobalLogical>| (r.left() + r.width() / 2.0, r.top() + r.height() / 2.0);
        assert_eq!(middle(look.drawn), middle(look.rest), "{effect:?}");
    }
}
}

on_both_paths! {
/// m4-plan E1: Wayfire's opening, zoom 400 ms circle, grows the window from a third of its
/// size about its middle as it fades in: nothing at its start, the circle's progress
/// halfway (sqrt(1 − 0.25) of the way), the window as it is at its end.
#[test]
fn wayfires_opening_zooms_from_a_third_along_the_circle() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let choice = TransitionChoice::Animate(
        TransitionDefaults::wayfire()
            .of(Trigger::Open)
            .cloned()
            .expect("an opening"),
    );
    fx.show(window(1), &choice, now);

    let start = frame(&mut fx, LEFT, window(1), now);
    assert_eq!(start.alpha, 0.0, "{start:?}");
    assert!((start.drawn.width() / rest().width() - 1.0 / 3.0).abs() < 1e-9);

    let halfway = frame(&mut fx, LEFT, window(1), after(now, 200));
    let progress = (1.0f64 - 0.25).sqrt();
    assert!((halfway.alpha - progress).abs() < 1e-3, "{halfway:?}");
    let scale = halfway.drawn.width() / rest().width();
    assert!(
        (scale - (1.0 / 3.0 + 2.0 / 3.0 * progress)).abs() < 1e-3,
        "{halfway:?}"
    );

    assert!(frame(&mut fx, LEFT, window(1), after(now, 400)).is_identity());
}
}

on_both_paths! {
/// m4-plan E15: a window's own opacity (alpha's) multiplies its look; back at 1 it is the
/// window as it is again.
#[test]
fn a_windows_opacity_multiplies_its_look_until_it_is_whole_again() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.set_opacity(window(1), 0.5);
    assert_eq!(fx.opacity(window(1)), 0.5);

    let dim = frame(&mut fx, LEFT, window(1), now);
    assert_eq!(dim.alpha, 0.5);
    assert!(!dim.is_identity());
    assert!(!fx.needs_frame(LEFT), "an opacity is a state, not a motion");

    fx.show(window(1), &fade(100), now);
    let fading = frame(&mut fx, LEFT, window(1), after(now, 50));
    assert!((fading.alpha - 0.25).abs() < 1e-9, "{fading:?}");

    fx.set_opacity(window(1), 1.0);
    assert!(frame(&mut fx, LEFT, window(1), after(now, 100)).is_identity());
    fx.set_opacity(window(2), 3.0);
    assert_eq!(fx.opacity(window(2)), 1.0, "clamped");
}
}

on_both_paths! {
/// T-K6.2 (judgment-log 142.7; m4-plan E14): a mode's windows in place each show at the
/// alpha it names for them (times their own opacity; the alpha in place apart, for their
/// popups), and a window it does not name stays whole (not dimmed with the others).
#[test]
fn a_window_not_named_by_the_in_place_alphas_stays_whole() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.set_opacity(window(2), 0.5);
    fx.set_in_place(Some(InPlace {
        alphas: [(window(2), 0.7), (window(3), 0.0)].into(),
        front: None,
    }));

    assert!(
        frame(&mut fx, LEFT, window(1), now).is_identity(),
        "not named: whole"
    );
    let named = frame(&mut fx, LEFT, window(2), now);
    assert!((named.alpha - 0.35).abs() < 1e-9, "{named:?}");
    assert_eq!(named.in_place, 0.7);
    let lifted = frame(&mut fx, LEFT, window(3), now);
    assert_eq!((lifted.alpha, lifted.in_place), (0.0, 0.0));

    fx.whole_in_place(window(3));
    assert!(frame(&mut fx, LEFT, window(3), now).is_identity(), "whole again");
    fx.set_in_place(None);
    let own = frame(&mut fx, LEFT, window(2), now);
    assert_eq!((own.alpha, own.in_place), (0.5, 1.0));
}
}

on_both_paths! {
/// m4-plan E4: a surface that is no window (an overlay panel) fades in as it maps: its
/// alpha on each frame, and the frames it asks for until its end.
#[test]
fn a_surface_fades_in_and_asks_for_frames_until_its_end() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let panel = SurfaceKey(7);
    fx.fade_in(panel, &fade(100), now);

    fx.begin_frame(LEFT, after(now, 50));
    assert!((fx.surface_alpha(LEFT, panel, after(now, 50)) - 0.5).abs() < 1e-9);
    assert!(fx.needs_frame(LEFT));
    fx.begin_frame(LEFT, after(now, 100));
    assert_eq!(fx.surface_alpha(LEFT, panel, after(now, 100)), 1.0);
    assert!(!fx.needs_frame(LEFT));

    assert_eq!(fx.surface_alpha(LEFT, SurfaceKey(8), now), 1.0, "no fade");
    fx.fade_in(panel, &TransitionChoice::AtOnce, now);
    assert_eq!(fx.surface_alpha(LEFT, panel, now), 1.0);
}
}

on_both_paths! {
/// m4-plan E4: Wayfire's start, 600 ms linear, fades the outputs in from black from the
/// first frame drawn; a start configured once a frame was drawn is nothing.
#[test]
fn the_start_fades_in_from_the_first_frame() {
    let mut fx: Fx = Fx::new();
    let start = at_ms(10_000);
    fx.set_startup(Some(spec(EffectKind::Fade, 600, Curve::wf_linear())));

    fx.begin_frame(LEFT, start);
    assert_eq!(fx.startup_cover(LEFT, start), Some(1.0));
    assert!(fx.needs_frame(LEFT));
    for ms in [100, 200] {
        fx.begin_frame(LEFT, after(start, ms));
    }
    fx.begin_frame(RIGHT, after(start, 300));
    let cover = fx.startup_cover(RIGHT, after(start, 300)).expect("a cover");
    assert!((cover - 0.5).abs() < 1e-9, "{cover}");
    for ms in [400, 500] {
        fx.begin_frame(LEFT, after(start, ms));
    }
    fx.begin_frame(LEFT, after(start, 600));
    assert_eq!(fx.startup_cover(LEFT, after(start, 600)), None);
    assert!(!fx.needs_frame(LEFT));

    let mut late = quiet_desktop();
    late.set_startup(Some(spec(EffectKind::Fade, 600, Curve::wf_linear())));
    late.begin_frame(LEFT, start);
    assert_eq!(late.startup_cover(LEFT, start), None);
}
}

/// Where a window squeezes into in the tests: a point at the bottom middle of an output.
fn bottom_middle() -> Rect<f64, GlobalLogical> {
    Rect::new(
        Point::new(960.0, 1080.0),
        Size::new(0.0, 0.0).expect("a size"),
    )
    .expect("a point")
}

fn squeezimize(ms: u64) -> TransitionChoice {
    TransitionChoice::Animate(TransitionSpec {
        params: Some(EffectParams::Squeezimize {
            target: Some(bottom_middle()),
        }),
        ..spec(EffectKind::Squeezimize, ms, Curve::wf_sigmoid())
    })
}

on_both_paths! {
/// m4-plan E3: Wayfire's minimize, squeezimize 500 ms sigmoid, squeezes the window into its
/// target along the sigmoid, opaque and at its place (the squeeze bends it), drawn until its
/// end; and a restore squeezes it back out.
#[test]
fn wayfires_minimize_squeezes_the_window_into_its_target_along_the_sigmoid() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let id = window(1);
    fx.hide(id, &squeezimize(500), now);

    for ms in [100, 250, 400] {
        let look = frame(&mut fx, LEFT, id, after(now, ms));
        let squeeze = look.squeeze.expect("squeezing");
        let progress = Curve::wf_sigmoid().value(ms as f64 / 500.0);
        assert!((squeeze.t - progress).abs() < 1e-9, "{ms}: {look:?}");
        assert_eq!(squeeze.into, bottom_middle());
        assert_eq!((look.alpha, look.drawn), (1.0, rest()), "{ms}");
        assert!(!look.is_identity());
        assert!(fx.needs_frame(LEFT));
        assert!(fx.vanishing(id, after(now, ms)), "drawn while it squeezes");
    }
    frame(&mut fx, LEFT, id, after(now, 500));
    assert!(!fx.vanishing(id, after(now, 500)), "gone at its end");
    assert!(!fx.needs_frame(LEFT));

    let back = after(now, 1000);
    fx.show(id, &squeezimize(500), back);
    let look = frame(&mut fx, LEFT, id, after(back, 250));
    let squeeze = look.squeeze.expect("squeezing out");
    assert!((squeeze.t - (1.0 - Curve::wf_sigmoid().value(0.5))).abs() < 1e-9);
    assert!(frame(&mut fx, LEFT, id, after(back, 500)).is_identity());
}
}

on_both_paths! {
/// m4-plan E3: a restore halfway through a minimize's squeeze goes on from where the squeeze
/// is, back out of the same target, whatever the restore's own effect.
#[test]
fn a_restore_during_a_squeeze_goes_on_from_it() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let id = window(1);
    fx.hide(id, &squeezimize(500), now);
    let halfway = frame(&mut fx, LEFT, id, after(now, 250))
        .squeeze
        .expect("squeezing");

    fx.show(id, &fade(500), after(now, 250));
    let next = frame(&mut fx, LEFT, id, after(now, 260));

    let squeeze = next.squeeze.expect("still squeezed");
    assert_eq!(squeeze.into, bottom_middle());
    assert!(
        (squeeze.t - halfway.t).abs() < 0.1,
        "{next:?} after {halfway:?}"
    );
    assert!(frame(&mut fx, LEFT, id, after(now, 750)).is_identity());
}
}

on_both_paths! {
/// m4-plan E5: the mesh the drag of a window wobbles on, its bounds, and the window back as
/// it is (no mesh) once it rests at its new place; the rectangle the pointer drags may change
/// its size (a maximized window leaving its maximize) and the mesh takes it.
#[test]
fn a_dragged_window_wobbles_and_rests_where_it_was_dropped() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let id = window(1);
    fx.grab(id, &crate::fx::SimulationChoice::BuiltIn(WobblyParams::WAYFIRE), rest(), Scale120::ONE, Point::new(110.0, 60.0), now);
    let moved = Rect::new(Point::new(400.0, 250.0), rest().size()).expect("a rectangle");
    fx.drag_to(id, moved, Scale120::ONE, after(now, 30));

    let look = frame(&mut fx, LEFT, id, after(now, 40));
    let mesh = look.mesh.expect("it wobbles");
    let bounds = fx
        .mesh_bounds(id, rest(), after(now, 40))
        .expect("its bounds");
    assert_eq!(bounds, mesh.bounds());

    let smaller = Rect::new(
        Point::new(380.0, 240.0),
        Size::new(200.0, 150.0).expect("a size"),
    )
    .expect("a rectangle");
    fx.drag_to(id, smaller, Scale120::ONE, after(now, 50));
    fx.release(id, after(now, 60));
    let mut target = after(now, 60);
    let rested = loop {
        target = after(target, 7);
        let look = frame(&mut fx, LEFT, id, target);
        if !fx.needs_frame(LEFT) {
            break look;
        }
        assert!(
            target < after(now, 3060),
            "it rests within 3 s of the release"
        );
    };
    assert!(rested.is_identity(), "{rested:?}");
    assert_eq!(fx.mesh_bounds(id, rest(), target), None);
}
}

on_both_paths! {
/// m4-plan E5: a window that still wobbles, placed where fx was not told of (its resize by
/// the pointer, an output that went away), is drawn where its frame rests now: the mesh keeps
/// its place relative to the rectangle it springs to, carried onto the frame's rest, its
/// bounds with it.
#[test]
fn a_wobbling_window_placed_without_fx_wobbles_where_it_rests_now() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let id = window(1);
    fx.grab(id, &crate::fx::SimulationChoice::BuiltIn(WobblyParams::WAYFIRE), rest(), Scale120::ONE, Point::new(110.0, 60.0), now);
    let moved = Rect::new(Point::new(400.0, 250.0), rest().size()).expect("a rectangle");
    fx.drag_to(id, moved, Scale120::ONE, after(now, 30));
    fx.release(id, after(now, 31));
    let target = after(now, 60);

    fx.begin_frame(LEFT, target);
    let told = fx.sample(LEFT, id, moved, target).mesh.expect("it wobbles");
    let elsewhere = Rect::new(
        Point::new(900.0, 500.0),
        Size::new(800.0, 150.0).expect("a size"),
    )
    .expect("a rectangle");
    let drawn = fx
        .sample(LEFT, id, elsewhere, target)
        .mesh
        .expect("it wobbles");

    for (p, q) in told.points().iter().zip(drawn.points()) {
        let want = (
            elsewhere.left() + (p.x() - moved.left()) * 2.0,
            elsewhere.top() + (p.y() - moved.top()) * 0.5,
        );
        assert!(
            (q.x() - want.0).abs() < 1e-9 && (q.y() - want.1).abs() < 1e-9,
            "{q:?} != {want:?}"
        );
    }
    assert_eq!(fx.mesh_bounds(id, elsewhere, target), Some(drawn.bounds()));
    assert_eq!(fx.mesh_bounds(id, moved, target), Some(told.bounds()));
}
}

on_both_paths! {
/// CP-M4-2's K2-2: whether a window wobbles on a frame depends on the frame's target only,
/// not on the order the outputs draw in: around the settling, a slow output's frame for an
/// earlier target drawn after a fast output's later one sees what it would have seen first.
#[test]
fn whether_a_window_wobbles_does_not_depend_on_the_order_outputs_draw_in() {
    let start = at_ms(10_000);
    // The drag, and the frames of a third output every 4 ms after it up to `until`.
    let script = |fx: &mut Fx, until: MonoTime| {
        let id = window(1);
        fx.grab(id, &crate::fx::SimulationChoice::BuiltIn(WobblyParams::WAYFIRE), rest(), Scale120::ONE, Point::new(110.0, 60.0), start);
        let moved = Rect::new(Point::new(400.0, 250.0), rest().size()).expect("a rectangle");
        fx.drag_to(id, moved, Scale120::ONE, after(start, 30));
        fx.release(id, after(start, 31));
        let mut target = after(start, 31);
        while target < until {
            fx.begin_frame(OutputId(3), target);
            fx.sample(OutputId(3), id, rest(), target);
            target = after(target, 4);
        }
    };
    // Find the frame at which the mesh first rests, on a 240 Hz grid of targets.
    let mut probe = quiet_desktop();
    script(&mut probe, after(start, 31));
    let mut settle = after(start, 31);
    loop {
        settle = settle
            .checked_add(Duration::from_nanos(4_166_667))
            .expect("a time");
        probe.begin_frame(LEFT, settle);
        if probe.sample(LEFT, window(1), rest(), settle).mesh.is_none() {
            break;
        }
        assert!(settle < after(start, 3100));
    }
    let late = settle;
    let early = MonoTime::from_since_origin(settle.since_origin() - Duration::from_millis(12));
    let draw = |fx: &mut Fx, output: OutputId, target: MonoTime| {
        fx.begin_frame(output, target);
        let look = fx.sample(output, window(1), rest(), target);
        (look, fx.needs_frame(output))
    };

    let before = MonoTime::from_since_origin(early.since_origin() - Duration::from_millis(5));
    let mut a = quiet_desktop();
    script(&mut a, before);
    let a_late = draw(&mut a, LEFT, late);
    let a_early = draw(&mut a, RIGHT, early);
    let mut b = quiet_desktop();
    script(&mut b, before);
    let b_early = draw(&mut b, RIGHT, early);
    let b_late = draw(&mut b, LEFT, late);

    assert_eq!(a_early, b_early);
    assert_eq!(a_late, b_late);
    assert!(
        a_early.0.mesh.is_some(),
        "still wobbling before: {a_early:?}"
    );
}
}

on_both_paths! {
/// m4-plan E5: windows wobble only with springs: without, a drag moves the window as it is.
#[test]
fn a_window_does_not_wobble_without_springs() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let id = window(1);
    fx.grab(
        id,
        &crate::fx::SimulationChoice::None,
        rest(),
        Scale120::ONE,
        Point::new(110.0, 60.0),
        now,
    );
    let moved = Rect::new(Point::new(400.0, 250.0), rest().size()).expect("a rectangle");
    fx.drag_to(id, moved, Scale120::ONE, after(now, 30));
    assert!(!fx.holds(id));
    assert!(frame(&mut fx, LEFT, id, after(now, 40)).is_identity());
    assert!(!fx.needs_frame(LEFT));
}
}

on_both_paths! {
/// m4-plan E2: Wayfire's close, zap 250 ms linear, as kokeWM reads it (J-1111): the window
/// fades out as it folds like a screen turned off, its height first into a line two logical
/// pixels high (the first half), then the line's width into a dot (the second half), about
/// its middle. The opening by zap is the same backwards: a dot grows into a line, the line
/// into the window.
#[test]
fn a_zap_folds_the_window_into_a_line_then_a_dot_as_it_fades() {
    let zap = TransitionChoice::Animate(
        TransitionDefaults::wayfire()
            .of(Trigger::Close)
            .cloned()
            .expect("a close"),
    );
    let TransitionChoice::Animate(close) = &zap else {
        unreachable!()
    };
    assert_eq!(close.effect, EffectKind::Zap);
    let middle =
        |r: Rect<f64, GlobalLogical>| (r.left() + r.width() / 2.0, r.top() + r.height() / 2.0);
    let close_at = |ms: u64| {
        let mut fx = quiet_desktop();
        let now = at_ms(10_000);
        fx.show(window(1), &TransitionChoice::AtOnce, now);
        fx.hide(window(1), &zap, now);
        frame(&mut fx, LEFT, window(1), after(now, ms))
    };
    let (w, h) = (rest().width(), rest().height());

    let start = close_at(0);
    assert_eq!((start.drawn, start.alpha), (rest(), 1.0), "{start:?}");

    let quarter = close_at(62);
    assert!(
        (quarter.alpha - (1.0 - 62.0 / 250.0)).abs() < 1e-9,
        "{quarter:?}"
    );
    assert_eq!(quarter.drawn.width(), w, "{quarter:?}");
    let folded = 62.0 / 125.0;
    let line = 2.0 / h;
    assert!(
        (quarter.drawn.height() / h - (1.0 - folded * (1.0 - line))).abs() < 1e-9,
        "{quarter:?}"
    );

    let half = close_at(125);
    assert!((half.alpha - 0.5).abs() < 1e-9, "{half:?}");
    assert_eq!(half.drawn.width(), w, "{half:?}");
    assert!((half.drawn.height() - 2.0).abs() < 1e-9, "a line: {half:?}");

    let three_quarters = close_at(187);
    assert!(
        (three_quarters.drawn.height() - 2.0).abs() < 1e-9,
        "{three_quarters:?}"
    );
    let narrowed = 62.0 / 125.0;
    let dot = 2.0 / w;
    assert!(
        (three_quarters.drawn.width() / w - (1.0 - narrowed * (1.0 - dot))).abs() < 1e-9,
        "{three_quarters:?}"
    );
    for look in [&quarter, &half, &three_quarters] {
        let (x, y) = middle(look.drawn);
        let (rx, ry) = middle(rest());
        assert!((x - rx).abs() < 1e-9 && (y - ry).abs() < 1e-9, "{look:?}");
    }

    // Opened by zap, a dot a quarter of the way in: the line still grows wide.
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.show(window(1), &zap, now);
    let opening = frame(&mut fx, LEFT, window(1), after(now, 62));
    assert!((opening.drawn.height() - 2.0).abs() < 1e-9, "{opening:?}");
    assert!(opening.drawn.width() < w, "{opening:?}");
    assert!((opening.alpha - 62.0 / 250.0).abs() < 1e-9, "{opening:?}");
}
}

on_both_paths! {
/// m4-plan E16: a window's own rotation (wrot's) turns its look about its middle, clockwise,
/// kept in (−π, π]; back at 0 (one window, or every window at once) it is the window as it is
/// again.
#[test]
fn a_windows_rotation_turns_its_look_until_it_is_straight_again() {
    use std::f64::consts::{FRAC_PI_4, PI};

    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.set_rotation(window(1), FRAC_PI_4);
    assert_eq!(fx.rotation(window(1)), FRAC_PI_4);

    let turned = frame(&mut fx, LEFT, window(1), now);
    assert_eq!(turned.rotation, FRAC_PI_4);
    assert_eq!(turned.drawn, rest(), "turned about its middle, not moved");
    assert!(!turned.is_identity());
    assert!(!fx.needs_frame(LEFT), "a rotation is a state, not a motion");

    fx.set_rotation(window(1), 2.0 * PI + 0.5);
    assert!(
        (fx.rotation(window(1)) - 0.5).abs() < 1e-12,
        "a whole turn more"
    );
    fx.set_rotation(window(1), -PI);
    assert_eq!(fx.rotation(window(1)), PI);
    fx.set_rotation(window(1), 2.0 * PI);
    assert_eq!(fx.rotation(window(1)), 0.0, "a whole turn is straight");
    assert!(frame(&mut fx, LEFT, window(1), now).is_identity());

    fx.set_rotation(window(1), 1.0);
    fx.set_rotation(window(2), -1.0);
    fx.set_rotation(window(3), f64::NAN);
    assert_eq!(fx.rotation(window(3)), 0.0, "no angle is straight");
    assert_eq!(fx.turned(), [window(1), window(2)].into());
    for id in [window(1), window(2)] {
        fx.straighten(id);
        assert_eq!(fx.rotation(id), 0.0);
        assert!(frame(&mut fx, LEFT, id, now).is_identity());
    }
    fx.set_rotation(window(1), 1.0);
    fx.forget(window(1));
    assert_eq!(fx.rotation(window(1)), 0.0);
}
}

on_both_paths! {
/// m4-plan E17, E18: an output's level (its screen zoom, its lens) eases to where it is set
/// over its spec's time, from wherever it is, asking for frames until it gets there; at once
/// without a spec. Unset, a level is its rest (1 for the zoom, 0 for the lens).
#[test]
fn an_outputs_level_eases_to_where_it_is_set() {
    use crate::fx::OutputLevel;

    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let smooth = spec(EffectKind::Fade, 300, Curve::wf_linear());
    assert_eq!(fx.level(LEFT, OutputLevel::Zoom, now), 1.0);
    assert_eq!(fx.level(LEFT, OutputLevel::Lens, now), 0.0);

    fx.set_level(LEFT, OutputLevel::Zoom, 3.0, Some(&smooth), now);
    assert_eq!(fx.level_target(LEFT, OutputLevel::Zoom), 3.0);
    fx.begin_frame(LEFT, after(now, 150));
    assert!((fx.level(LEFT, OutputLevel::Zoom, after(now, 150)) - 2.0).abs() < 1e-9);
    assert!(fx.needs_frame(LEFT));
    assert_eq!(
        fx.level(RIGHT, OutputLevel::Zoom, after(now, 150)),
        1.0,
        "its own"
    );

    fx.set_level(LEFT, OutputLevel::Zoom, 1.0, Some(&smooth), after(now, 150));
    fx.begin_frame(LEFT, after(now, 300));
    let back = fx.level(LEFT, OutputLevel::Zoom, after(now, 300));
    assert!(back > 1.0 && back < 2.0, "on its way back from 2: {back}");
    fx.begin_frame(LEFT, after(now, 450));
    assert_eq!(fx.level(LEFT, OutputLevel::Zoom, after(now, 450)), 1.0);
    assert!(!fx.needs_frame(LEFT));

    fx.set_level(RIGHT, OutputLevel::Lens, 1.0, None, now);
    assert_eq!(fx.level(RIGHT, OutputLevel::Lens, now), 1.0, "at once");
    fx.output_gone(RIGHT);
    assert_eq!(fx.level(RIGHT, OutputLevel::Lens, now), 0.0);
}
}

on_both_paths! {
/// CP-M4-4 R1-1 (m4-plan E5, E16): the pointer grabs a turned window at the point of its
/// frame drawn under the pointer: a window turned upside down, grabbed at its drawn top-left,
/// holds its frame's bottom-right corner, which follows the drag exactly while the other
/// corners spring after it.
#[test]
fn a_turned_window_is_grabbed_where_it_is_drawn_under_the_pointer() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let id = window(1);
    fx.set_rotation(id, std::f64::consts::PI);
    let r = rest();
    fx.grab(id, &crate::fx::SimulationChoice::BuiltIn(WobblyParams::WAYFIRE), r, Scale120::ONE, Point::new(r.left(), r.top()), now);
    let moved =
        Rect::new(Point::new(r.left() + 120.0, r.top() + 40.0), r.size()).expect("a rectangle");
    fx.drag_to(id, moved, Scale120::ONE, after(now, 5));

    let target = after(now, 20);
    fx.begin_frame(LEFT, target);
    let visual = fx.sample(LEFT, id, moved, target);
    let points = visual.mesh.expect("it wobbles").points().to_owned();
    let held = points[15];
    assert!(
        (held.x() - moved.right()).abs() < 1e-9 && (held.y() - moved.bottom()).abs() < 1e-9,
        "the bottom-right corner is held: {held:?}"
    );
    let first = points[0];
    assert!(
        (first.x() - moved.left()).hypot(first.y() - moved.top()) > 1.0,
        "the top-left corner springs after it: {first:?}"
    );
}
}

on_both_paths! {
/// CP-M4-4 R1-3: a grab kicks the mesh's springs only from the next point of the wobbly
/// grid (1/240 s). A frame whose target is before that point draws the window at rest, yet
/// asks for the next frame, which draws the wobble: the kick is not lost until the pointer
/// moves again.
#[test]
fn a_frame_before_the_grabs_kick_shows_asks_for_the_next() {
    let mut fx = quiet_desktop();
    let start = at_ms(100);
    let grab = start
        .checked_add(Duration::from_micros(500))
        .expect("a time");
    let id = window(1);
    fx.grab(id, &crate::fx::SimulationChoice::BuiltIn(WobblyParams::WAYFIRE), rest(), Scale120::ONE, Point::new(110.0, 60.0), grab);
    fx.release(id, after(start, 1));

    let first = frame(&mut fx, LEFT, id, after(start, 1));
    assert!(first.mesh.is_none(), "the kick shows from the next point");
    assert!(fx.needs_frame(LEFT), "yet the frame asks for the next");
    let next = frame(&mut fx, LEFT, id, after(start, 5));
    assert!(next.mesh.is_some(), "it wobbles: {next:?}");
}
}

#[test]
fn tilt_continues_through_the_back_and_returns_to_flat_after_a_full_turn() {
    use std::f64::consts::{PI, TAU};
    let flat = super::Tilt::default();
    for (yaw, pitch) in [(PI, 0.0), (0.0, -PI)] {
        let tilt = flat.rotated(yaw, pitch);
        let visual = VisualState {
            tilt,
            ..VisualState::identity(rest())
        };
        let quad = visual.projection().project(rest()).expect("visible back");
        assert!(!quad.faces_front());
        assert!(tilt.rotated(yaw, pitch).is_flat());
        assert_eq!(tilt.rotated(f64::NAN, 1.0), tilt);
    }
    assert!(
        flat.rotated(2.0 * TAU, 0.0)
            .rotated(0.0, -3.0 * TAU)
            .is_flat()
    );
    let mut tilt = flat;
    for _ in 0..900 {
        tilt = tilt.rotated(0.4_f64.to_radians(), 0.0);
    }
    assert!(tilt.is_flat());
}

#[test]
fn a_horizontal_drag_still_turns_about_the_screen_axis_after_a_vertical_flip() {
    let flat = super::Tilt::default();
    let projected_right = |tilt| {
        let visual = VisualState {
            tilt,
            ..VisualState::identity(rest())
        };
        visual.projection().map(Point::new(500.0, 200.0)).unwrap()
    };
    let front = projected_right(flat.rotated(0.7, 0.0));
    let back = projected_right(flat.rotated(0.0, std::f64::consts::PI).rotated(0.7, 0.0));
    assert!((front.x() - back.x()).abs() < 1e-9);
}

on_both_paths! {
/// A window squeezed into a target on another output shows there on its way: the outputs pick
/// it by where its mesh is, not by its place alone.
#[test]
fn a_window_squeezed_onto_another_output_is_drawn_there() {
    let mut fx = quiet_desktop();
    let id = window(1);
    let start = at_ms(10_000);
    let into = Rect::from_edges(2500.0, 900.0, 2540.0, 910.0).expect("a rectangle");
    let choice = TransitionChoice::Animate(TransitionSpec {
        params: Some(EffectParams::Squeezimize { target: Some(into) }),
        ..spec(EffectKind::Squeezimize, 500, Curve::wf_sigmoid())
    });
    fx.hide(id, &choice, start);
    let t = after(start, 250);
    let visual = frame(&mut fx, LEFT, id, t);
    let squeezed = visual.squeeze.expect("squeezing");
    assert_eq!(squeezed.into, into);
    let there = Rect::from_edges(1920.0, 0.0, 3840.0, 1080.0).expect("a rectangle");
    let bounds = fx.drawn_bounds(id, rest(), &[rest()], t);
    assert!(bounds.iter().any(|b| b.intersects(&there)), "{bounds:?}");
}
}

on_both_paths! {
/// kokeWM's own effects draw a window off its rest by a squeeze alone, which is told ahead
/// ([`Fx::leaves_its_rest`]): squeezimize's, or one that the effect after it goes on with. The
/// others draw it within its rest, unbent and unturned.
#[test]
fn only_a_squeeze_takes_a_window_off_its_rest() {
    let of = |effect| TransitionChoice::Animate(spec(effect, 400, Curve::wf_linear()));
    let id = window(1);
    let start = at_ms(10_000);
    let stays = |fx: &mut Driven, from: MonoTime| {
        for ms in (0..=400).step_by(40) {
            let t = after(from, ms);
            let look = frame(fx, LEFT, id, t);
            assert!(!fx.leaves_its_rest(id, t), "+{ms}");
            assert!(look.squeeze.is_none() && look.mesh.is_none(), "+{ms}: {look:?}");
            assert_eq!(look.rotation, 0.0, "+{ms}: {look:?}");
            let (r, d) = (rest(), look.drawn);
            let across = r.left() <= d.left() + 1e-9 && d.right() <= r.right() + 1e-9;
            let down = r.top() <= d.top() + 1e-9 && d.bottom() <= r.bottom() + 1e-9;
            assert!(across && down, "+{ms}: {look:?}");
        }
    };
    for choice in [
        fade(400),
        zoom(400),
        of(EffectKind::Zap),
        of(EffectKind::Slide),
        of(EffectKind::Crossfade),
        // Squeezed into nothing, it fades.
        of(EffectKind::Squeezimize),
    ] {
        let mut fx = quiet_desktop();
        fx.show(id, &choice, start);
        stays(&mut fx, start);
        let hidden = after(start, 1000);
        fx.hide(id, &choice, hidden);
        stays(&mut fx, hidden);
    }

    let mut fx = quiet_desktop();
    fx.hide(id, &squeezimize(400), start);
    assert!(fx.leaves_its_rest(id, after(start, 200)));
    fx.show(id, &fade(400), after(start, 200));
    let look = frame(&mut fx, LEFT, id, after(start, 300));
    assert!(look.squeeze.is_some(), "{look:?}");
    assert!(fx.leaves_its_rest(id, after(start, 300)), "it goes on squeezed");
}
}

on_both_paths! {
#[test]
fn tilted_windows_stay_planar_during_a_drag_and_shrink_towards_the_minimize_target() {
    let mut fx = quiet_desktop();
    let id = window(1);
    let now = at_ms(10_000);
    fx.set_tilt(id, crate::fx::Tilt::default().rotated(-1.0, 0.5));
    fx.grab(id, &crate::fx::SimulationChoice::BuiltIn(WobblyParams::WAYFIRE), rest(), Scale120::ONE, Point::new(110.0, 60.0), now);
    assert!(frame(&mut fx, LEFT, id, after(now, 10)).mesh.is_none());
    fx.release(id, after(now, 20));
    let start = after(now, 500);
    fx.hide(id, &squeezimize(500), start);
    let visual = frame(&mut fx, LEFT, id, after(start, 250));
    assert!(visual.squeeze.is_none());
    assert!(visual.drawn.left() > rest().left());
    assert!(visual.drawn.width() < rest().width());
    assert!(!visual.projection().is_affine());
}

#[test]
fn tilt_projects_the_window_and_its_damage_about_the_middle() {
    let mut fx = quiet_desktop();
    let id = window(1);
    let now = at_ms(10_000);
    let tilt = crate::fx::Tilt::default().rotated(0.8, 0.0);
    fx.set_tilt(id, tilt);
    let visual = frame(&mut fx, LEFT, id, now);
    assert!(!visual.is_identity());
    assert!(!fx.rests(id, now));
    assert!(!fx.needs_frame(LEFT));
    let map = visual.projection();
    let center = map.map(Point::new(300.0, 200.0)).expect("center");
    assert!((center.x() - 300.0).abs() < 1e-9 && (center.y() - 200.0).abs() < 1e-9);
    let quad = map.project(rest()).expect("visible");
    assert!(quad.faces_front());
    assert_ne!(quad.w()[0], quad.w()[1]);
    assert_eq!(fx.drawn_bounds(id, rest(), &[rest()], now), [quad.bounds()]);
    assert!(quad.bounds().height() > rest().height());

    fx.set_rotation(id, std::f64::consts::FRAC_PI_2);
    let turned = frame(&mut fx, LEFT, id, now).projection();
    let combined = turned.project(rest()).expect("visible").bounds();
    assert!((combined.width() - quad.bounds().height()).abs() < 1e-9);
    fx.set_tilt(window(2), tilt);
    fx.straighten(id);
    assert!(frame(&mut fx, LEFT, id, now).is_identity());
    assert!(fx.rests(id, now));
    assert_eq!(fx.tilt(window(2)), tilt);
    fx.forget(window(2));
    assert!(fx.tilt(window(2)).is_flat());
}
}

/// P4-05 (judgment-log 146.5): a window rests while fx holds nothing for it but a static
/// opacity; a rotation, a transition, a wobble and a crossfade waiting for its transaction
/// each keep it from resting. Judged by what fx holds, without evaluating a look.
#[test]
fn a_window_rests_unless_fx_holds_something_for_it() {
    let now = at_ms(10_000);
    let mut fx: Fx = Fx::new();
    let id = window(1);
    assert!(fx.rests(id, now), "nothing held");
    fx.set_opacity(id, 0.5);
    assert!(fx.rests(id, now), "a static opacity");
    fx.set_rotation(id, 0.3);
    assert!(!fx.rests(id, now), "turned");
    fx.set_rotation(id, 0.0);
    assert!(fx.rests(id, now), "straight again");

    fx.show(window(2), &zoom(400), now);
    assert!(!fx.rests(window(2), now), "a transition");
    fx.grab(
        window(3),
        &crate::fx::SimulationChoice::BuiltIn(WobblyParams::WAYFIRE),
        rest(),
        Scale120::ONE,
        Point::new(110.0, 60.0),
        now,
    );
    assert!(!fx.rests(window(3), now), "a wobble");
    fx.seed_crossfade(
        window(4),
        rest(),
        &spec(EffectKind::Fade, 300, Curve::wf_linear()),
        now,
    )
    .expect("a seed");
    assert!(!fx.rests(window(4), now), "a crossfade's seed");
    assert!(fx.rests(window(5), now), "another window");
}
