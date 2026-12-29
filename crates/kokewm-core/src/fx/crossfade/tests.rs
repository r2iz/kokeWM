// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: grid's crossfade (m4-plan E11, 3 の 8): seeded when the command applies, started when
//! the window's transaction lets its new place go, drawn from the old place to the new one as
//! the old contents fade into the new, and ended as the other images of fx are; on both paths
//! (`fx::both_paths`: J-6280).

use std::rc::Rc;
use std::time::Duration;

use koke_anim::Curve;
use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_time::MonoTime;

use crate::fx::both_paths::{Driven, driven, on_both_paths};
use crate::fx::{EffectKind, Fx, TransitionSpec};
use crate::input::OutputId;
use crate::wm::{Desk, WindowId};

const LEFT: OutputId = OutputId(1);

type Image = Rc<&'static str>;

fn window(index: u32) -> WindowId {
    WindowId::from_parts(index, 0)
}

fn at_ms(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs(1000) + Duration::from_millis(ms))
}

fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rectangle")
}

/// Where the window was before the grid's command.
fn old() -> Rect<f64, GlobalLogical> {
    rect(100.0, 100.0, 400.0, 300.0)
}

/// Its slot.
fn new() -> Rect<f64, GlobalLogical> {
    rect(0.0, 0.0, 960.0, 1080.0)
}

/// grid's crossfade as linear, so that its progress is its time's.
fn crossfade(ms: u64) -> TransitionSpec {
    TransitionSpec {
        effect: EffectKind::Crossfade,
        duration: Duration::from_millis(ms),
        curve: Curve::Linear,
        params: None,
    }
}

fn quiet_desktop() -> Driven<Image> {
    let mut fx = Fx::new();
    fx.begin_frame(LEFT, at_ms(0));
    driven(fx, old())
}

/// A crossfade seeded at `now` with `image`, its window at `old`.
fn seeded(fx: &mut Driven<Image>, now: MonoTime, image: &Image) {
    let id = fx
        .seed_crossfade(window(1), old(), &crossfade(300), now)
        .expect("a crossfade");
    fx.give_crossfade_image(id, Some(image.clone()));
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

on_both_paths! {
/// Until the window's transaction lets its new place go, nothing changes; then the window is
/// drawn from its old place to its new one, the old contents fading into the new (the mix
/// is the progress), and as it is at the end, its image let go.
#[test]
fn a_crossfade_starts_at_the_release_and_moves_the_window_as_its_contents_mix() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let image: Image = Rc::new("old contents");
    seeded(&mut fx, now, &image);

    fx.begin_frame(LEFT, after(now, 16));
    let waiting = fx.sample(LEFT, window(1), old(), after(now, 16));
    assert!(waiting.is_identity(), "{waiting:?}");
    assert!(fx.crossfade_image(window(1)).is_none());

    let released = after(now, 40);
    fx.start_crossfade(window(1), new(), released);
    fx.begin_frame(LEFT, after(released, 150));
    let half = fx.sample(LEFT, window(1), new(), after(released, 150));
    assert_eq!(half.crossfade, Some(0.5), "{half:?}");
    assert_eq!(half.rest, new());
    let expect = rect(
        lerp(100.0, 0.0, 0.5),
        lerp(100.0, 0.0, 0.5),
        lerp(400.0, 960.0, 0.5),
        lerp(300.0, 1080.0, 0.5),
    );
    assert!(
        (half.drawn.left() - expect.left()).abs() < 1e-9
            && (half.drawn.top() - expect.top()).abs() < 1e-9
            && (half.drawn.width() - expect.width()).abs() < 1e-9
            && (half.drawn.height() - expect.height()).abs() < 1e-9,
        "{half:?}"
    );
    assert_eq!(half.alpha, 1.0);
    assert!(Rc::ptr_eq(
        fx.crossfade_image(window(1)).expect("its image"),
        &image
    ));
    assert!(fx.needs_frame(LEFT));

    fx.begin_frame(LEFT, after(released, 300));
    let end = fx.sample(LEFT, window(1), new(), after(released, 300));
    assert!(end.is_identity(), "{end:?}");
    fx.begin_frame(LEFT, after(released, 600));
    assert!(!fx.needs_frame(LEFT));
    assert_eq!(Rc::strong_count(&image), 1, "its image went");
}
}

on_both_paths! {
/// A second command before the release keeps the first seed (the old contents are the
/// same); one seeded long ago and never released (no new place came) goes.
#[test]
fn a_seed_waits_for_its_release_once() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let image: Image = Rc::new("old contents");
    seeded(&mut fx, now, &image);
    assert!(
        fx.seed_crossfade(window(1), old(), &crossfade(300), after(now, 5))
            .is_none(),
        "seeded already"
    );
    fx.begin_frame(LEFT, after(now, 1_000));
    assert_eq!(Rc::strong_count(&image), 1, "never released: gone");
    fx.start_crossfade(window(1), new(), after(now, 1_000));
    fx.begin_frame(LEFT, after(now, 1_016));
    assert!(
        fx.sample(LEFT, window(1), new(), after(now, 1_016))
            .is_identity()
    );
}
}

on_both_paths! {
/// A crossfade ends early as the other images of fx: the image could not be made, its copy
/// was dropped (J-1037), the session locked or the device was lost, the window went, or the
/// simulation jumped. The window is then drawn where it is, as it is.
#[test]
fn a_crossfade_ends_early_as_its_image_goes() {
    for how in ["refused", "dropped", "ended", "forgotten", "jump"] {
        let mut fx = quiet_desktop();
        let now = at_ms(10_000);
        let image: Image = Rc::new("old contents");
        let id = fx
            .seed_crossfade(window(1), old(), &crossfade(300), now)
            .expect("a crossfade");
        if how == "refused" {
            fx.give_crossfade_image(id, None);
        } else {
            fx.give_crossfade_image(id, Some(image.clone()));
        }
        fx.start_crossfade(window(1), new(), after(now, 10));
        let mut target = after(now, 50);
        match how {
            "dropped" => fx.lose_images(|i| **i == "old contents"),
            "ended" => fx.end_images(),
            "forgotten" => fx.forget(window(1)),
            "jump" => target = after(now, 1_000),
            _ => {}
        }
        fx.begin_frame(LEFT, target);
        let look = fx.sample(LEFT, window(1), new(), target);
        assert!(look.is_identity(), "{how}: {look:?}");
        assert_eq!(Rc::strong_count(&image), 1, "{how}");
    }
}
}

on_both_paths! {
/// A new command during a crossfade starts the next one from where the window is drawn, and
/// goes on with the mix of its contents (CP-M4-4 R2-5): the old contents half shown stay half
/// shown and fade on into the new ones over the next crossfade; the newer seed's image (the
/// window's contents as they were at the command) is not needed and goes.
#[test]
fn a_crossfade_during_another_goes_on_from_where_the_window_is_drawn() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let image: Image = Rc::new("old contents");
    seeded(&mut fx, now, &image);
    fx.start_crossfade(window(1), new(), now);
    fx.begin_frame(LEFT, after(now, 150));
    let half = fx.sample(LEFT, window(1), new(), after(now, 150));
    assert_eq!(half.crossfade, Some(0.5));

    let second: Image = Rc::new("newer");
    let id = fx
        .seed_crossfade(window(1), new(), &crossfade(300), after(now, 150))
        .expect("another crossfade");
    fx.give_crossfade_image(id, Some(second.clone()));
    let third = rect(960.0, 0.0, 960.0, 1080.0);
    fx.start_crossfade(window(1), third, after(now, 150));
    fx.begin_frame(LEFT, after(now, 150));
    let from = fx.sample(LEFT, window(1), third, after(now, 150));
    assert_eq!(from.drawn, half.drawn, "{from:?}");
    assert_eq!(from.crossfade, Some(0.5), "the mix goes on: {from:?}");
    assert!(Rc::ptr_eq(
        fx.crossfade_image(window(1)).expect("an image"),
        &image
    ));
    assert_eq!(Rc::strong_count(&second), 1, "the newer image went");

    fx.begin_frame(LEFT, after(now, 300));
    let on = fx.sample(LEFT, window(1), third, after(now, 300));
    assert_eq!(
        on.crossfade,
        Some(0.75),
        "half of the rest of the way: {on:?}"
    );
    fx.begin_frame(LEFT, after(now, 450));
    assert!(
        fx.sample(LEFT, window(1), third, after(now, 450))
            .is_identity()
    );
    fx.begin_frame(LEFT, after(now, 1_000));
    assert_eq!(
        Rc::strong_count(&image),
        1,
        "the old contents went at the end"
    );
}
}

on_both_paths! {
/// A crossfade that ended before the next one starts leaves the next its own image.
#[test]
fn a_crossfade_after_another_ended_starts_from_its_own_image() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let image: Image = Rc::new("old contents");
    seeded(&mut fx, now, &image);
    fx.start_crossfade(window(1), new(), now);
    let second: Image = Rc::new("newer");
    let id = fx
        .seed_crossfade(window(1), new(), &crossfade(300), after(now, 250))
        .expect("another crossfade");
    fx.give_crossfade_image(id, Some(second.clone()));
    let third = rect(960.0, 0.0, 960.0, 1080.0);
    fx.start_crossfade(window(1), third, after(now, 320));
    fx.begin_frame(LEFT, after(now, 320));
    let from = fx.sample(LEFT, window(1), third, after(now, 320));
    assert_eq!(from.crossfade, Some(0.0), "{from:?}");
    assert_eq!(from.drawn, new(), "from where the first ended");
    assert!(Rc::ptr_eq(
        fx.crossfade_image(window(1)).expect("an image"),
        &second
    ));
}
}

on_both_paths! {
/// CP-M4-4 R2-4 (as Q3-3 for a slide): a window that closes during its crossfade leaves its
/// ghost where the crossfade drew it then, not where the window rests.
#[test]
fn a_window_closed_during_its_crossfade_leaves_its_ghost_where_it_was_drawn() {
    use crate::fx::TransitionChoice;
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let image: Image = Rc::new("old contents");
    seeded(&mut fx, now, &image);
    fx.start_crossfade(window(1), new(), now);
    let mid = after(now, 150);
    fx.begin_frame(LEFT, mid);
    let drawn = fx.sample(LEFT, window(1), new(), mid).drawn;
    assert_ne!(drawn, new());

    let fade = TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Fade,
        duration: Duration::from_millis(200),
        curve: Curve::Linear,
        params: None,
    });
    let ghost = fx
        .close(window(1), new(), new(), &fade, mid)
        .expect("a ghost");
    fx.forget(window(1));
    fx.give_ghost_image(ghost, Some(Rc::new("last contents")));
    fx.begin_frame(LEFT, mid);
    let everywhere = rect(-5000.0, -5000.0, 10000.0, 10000.0);
    let ghosts: Vec<_> = fx
        .ghosts(LEFT, Desk::Monitors, &everywhere, mid, true)
        .iter()
        .map(|g| g.drawn)
        .collect();
    assert_eq!(ghosts, [drawn]);
}
}

on_both_paths! {
/// CP-M4-4 R2-2: a place at once during a crossfade (`Effect::None`, another effect, a
/// crossfade the gate refused, a place no transition was chosen for) ends it when the window's
/// transaction lets the place go (ADR-027 decision 6), not before: the window is then drawn
/// where it rests, as it is, and the old contents go.
#[test]
fn a_place_at_once_during_a_crossfade_ends_it_at_its_release() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let image: Image = Rc::new("old contents");
    seeded(&mut fx, now, &image);
    fx.start_crossfade(window(1), new(), now);

    fx.place_at_once(window(1), after(now, 150));
    fx.begin_frame(LEFT, after(now, 160));
    let waiting = fx.sample(LEFT, window(1), new(), after(now, 160));
    assert!(
        waiting.crossfade.is_some(),
        "until the release: {waiting:?}"
    );

    let third = rect(960.0, 0.0, 960.0, 1080.0);
    fx.start_crossfade(window(1), third, after(now, 170));
    fx.begin_frame(LEFT, after(now, 170));
    let placed = fx.sample(LEFT, window(1), third, after(now, 170));
    assert!(placed.is_identity(), "{placed:?}");
    assert!(fx.crossfade_image(window(1)).is_none());
    assert_eq!(Rc::strong_count(&image), 1, "the old contents went");
}
}

on_both_paths! {
/// CP-M4-4 R2-2: a place at once while a seed waits drops it: the release starts nothing, and
/// a crossfade seeded afterwards starts as any other.
#[test]
fn a_place_at_once_drops_the_seed_that_waits() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let image: Image = Rc::new("old contents");
    seeded(&mut fx, now, &image);

    fx.place_at_once(window(1), after(now, 5));
    assert_eq!(Rc::strong_count(&image), 1, "the seed went");
    fx.start_crossfade(window(1), new(), after(now, 40));
    fx.begin_frame(LEFT, after(now, 100));
    assert!(
        fx.sample(LEFT, window(1), new(), after(now, 100))
            .is_identity()
    );
    assert!(!fx.needs_frame(LEFT));

    let later: Image = Rc::new("later");
    seeded(&mut fx, after(now, 200), &later);
    fx.start_crossfade(window(1), old(), after(now, 210));
    fx.begin_frame(LEFT, after(now, 360));
    let half = fx.sample(LEFT, window(1), old(), after(now, 360));
    assert_eq!(half.crossfade, Some(0.5), "{half:?}");
}
}

on_both_paths! {
/// The places of one release after the seeded one (grid's slot from a maximize: the restore,
/// then the slot) keep the crossfade it started: it goes to where the window rests.
#[test]
fn the_later_places_of_one_release_keep_the_crossfade() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let image: Image = Rc::new("old contents");
    seeded(&mut fx, now, &image);
    let third = rect(960.0, 0.0, 960.0, 1080.0);
    fx.start_crossfade(window(1), new(), now);
    fx.start_crossfade(window(1), third, now);

    fx.begin_frame(LEFT, after(now, 150));
    let half = fx.sample(LEFT, window(1), third, after(now, 150));
    assert_eq!(half.crossfade, Some(0.5), "{half:?}");
    assert!(
        (half.drawn.left() - lerp(100.0, 960.0, 0.5)).abs() < 1e-9,
        "{half:?}"
    );
}
}
