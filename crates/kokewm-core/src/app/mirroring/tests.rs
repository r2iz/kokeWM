// SPDX-License-Identifier: GPL-3.0-or-later
//! What a mirror composes, shows and asks for, without a renderer.

use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};

use super::{Around, HidesDesktop, Mirror};
use crate::app::capture::Badge;
use crate::output::configure::HeadId;

/// A scene or an image: its number, and whether it is of a locked session.
#[derive(Clone, Debug, PartialEq)]
struct Shown(u32, bool);

impl HidesDesktop for Shown {
    fn hides_desktop(&self) -> bool {
        self.1
    }
}

const SOURCE: HeadId = HeadId(7);

fn mirror() -> Mirror<Shown, Shown> {
    Mirror::of(Some(SOURCE))
}

/// Composes the next scene, as a frame of the mirror does; returns whether there was one.
fn compose(mirror: &mut Mirror<Shown, Shown>, locked: bool) -> bool {
    let next = mirror.take_next(locked);
    let composed = next.is_some();
    if composed {
        *mirror.image_mut() = next;
        mirror.composed();
    }
    composed
}

fn ask(mirror: &mut Mirror<Shown, Shown>) -> Option<HeadId> {
    mirror.ask_source(|_| true)
}

#[test]
fn the_latest_scene_is_composed_once() {
    let mut mirror = mirror();
    mirror.hand_over(Shown(1, false));
    mirror.hand_over(Shown(2, false));

    assert!(compose(&mut mirror, false));
    assert_eq!(mirror.image(false), Some(&Shown(2, false)), "the latest");
    assert!(!compose(&mut mirror, false), "nothing new to compose");
    assert_eq!(mirror.image(false), Some(&Shown(2, false)), "it stays");
}

/// ADR-041 decision 4: not one frame of a locked session shows what was drawn before it.
#[test]
fn a_locked_session_shows_nothing_of_the_desktop() {
    let mut mirror = mirror();
    mirror.hand_over(Shown(1, false));
    compose(&mut mirror, false);
    mirror.hand_over(Shown(2, false));

    assert!(!compose(&mut mirror, true), "a scene of the desktop");
    assert_eq!(mirror.image(true), None, "black until a locked scene comes");

    mirror.hand_over(Shown(3, true));
    assert!(compose(&mut mirror, true));
    assert_eq!(mirror.image(true), Some(&Shown(3, true)));
    assert_eq!(
        mirror.image(false),
        Some(&Shown(3, true)),
        "unlocked: until the source's next scene"
    );
}

#[test]
fn a_change_around_the_image_is_a_frame_to_draw() {
    let mut mirror = mirror();
    let plain = Around::default();
    assert!(mirror.is_behind(plain), "its first frame");
    mirror.drew(plain, None);
    assert!(!mirror.is_behind(plain));

    let badge = Around {
        indicator: Some(Badge::Captured),
        ..plain
    };
    let locked = Around {
        locked: true,
        ..plain
    };
    assert!(mirror.is_behind(badge) && mirror.is_behind(locked));
    mirror.drew(badge, None);
    assert!(!mirror.is_behind(badge));
    let controlled = Around {
        indicator: Some(Badge::Controlled),
        ..plain
    };
    assert!(mirror.is_behind(controlled), "the badge's color changes");
}

#[test]
fn its_source_is_asked_once_for_the_first_scene() {
    let mut mirror = mirror();
    assert_eq!(ask(&mut mirror), Some(SOURCE));
    assert_eq!(ask(&mut mirror), None, "asked already");
    mirror.hand_over(Shown(1, false));
    assert_eq!(ask(&mut mirror), None);
    compose(&mut mirror, false);
    assert_eq!(ask(&mut mirror), None, "it has an image");

    mirror.forget();
    assert_eq!(mirror.image(false), None);
    assert_eq!(ask(&mut mirror), Some(SOURCE), "after a device loss");
    assert_eq!(ask(&mut Mirror::of(None)), None);
}

/// What was handed over is let go in the dark; the image is replaced once the screen is lit.
#[test]
fn a_mirror_lit_again_asks_for_a_new_scene() {
    let mut mirror = mirror();
    mirror.hand_over(Shown(1, false));
    compose(&mut mirror, false);
    mirror.drew(Around::default(), None);
    mirror.hand_over(Shown(2, false));

    mirror.went_dark();

    assert_eq!(mirror.image(false), None, "it is of before the dark");
    assert!(mirror.is_behind(Around::default()));
    assert!(!compose(&mut mirror, false), "the scene went");
    assert_eq!(ask(&mut mirror), Some(SOURCE));
    mirror.hand_over(Shown(3, false));
    compose(&mut mirror, false);
    assert_eq!(ask(&mut mirror), None);
    assert_eq!(mirror.image(false), Some(&Shown(3, false)));
}

/// A scene of the desktop dropped by a lock is asked for again after it.
#[test]
fn a_source_is_asked_again_for_a_scene_dropped() {
    let mut mirror = mirror();
    mirror.hand_over(Shown(1, false));
    compose(&mut mirror, true);
    assert_eq!(ask(&mut mirror), Some(SOURCE));
}

/// An idle source is asked for its scene again after a composition that failed, but one that
/// keeps failing does not keep its source drawing.
#[test]
fn a_composition_that_keeps_failing_waits_for_the_sources_next_frame() {
    let mut mirror = mirror();
    let fail = |mirror: &mut Mirror<Shown, Shown>| {
        mirror.hand_over(Shown(1, false));
        assert!(mirror.take_next(false).is_some());
        mirror.compose_failed(None)
    };
    assert!(fail(&mut mirror), "the first of a run");
    assert_eq!(ask(&mut mirror), Some(SOURCE));
    assert!(!fail(&mut mirror));
    assert_eq!(ask(&mut mirror), Some(SOURCE));
    for _ in 0..2 {
        assert!(!fail(&mut mirror));
        assert_eq!(ask(&mut mirror), None);
    }

    mirror.hand_over(Shown(2, false));
    assert!(compose(&mut mirror, false));
    assert!(fail(&mut mirror), "another run");
    assert_eq!(ask(&mut mirror), Some(SOURCE));
}

/// The image stays when the next scene cannot be composed, as an output's last frame does; its
/// source is asked for a scene that replaces it.
#[test]
fn a_composition_that_fails_leaves_the_image() {
    let mut mirror = mirror();
    mirror.hand_over(Shown(1, false));
    compose(&mut mirror, false);
    mirror.hand_over(Shown(2, false));
    assert!(mirror.take_next(false).is_some());
    mirror.compose_failed(None);

    assert_eq!(mirror.image(false), Some(&Shown(1, false)));
    assert_eq!(mirror.image(true), None, "locked");
    assert!(!mirror.has_next());
    assert_eq!(ask(&mut mirror), Some(SOURCE), "the image is behind");

    mirror.hand_over(Shown(3, false));
    compose(&mut mirror, false);
    assert_eq!(ask(&mut mirror), None);
}

/// A scene whose failure passes by itself is composed by the next frame, its source not asked;
/// one of the desktop is not, once the session is locked.
#[test]
fn a_scene_given_back_is_composed_next() {
    let mut mirror = mirror();
    let give_back = |mirror: &mut Mirror<Shown, Shown>| {
        let scene = mirror.take_next(false).expect("a scene");
        mirror.compose_failed(Some(scene))
    };
    mirror.hand_over(Shown(1, false));
    assert!(give_back(&mut mirror), "the first of a run");
    for _ in 0..5 {
        assert!(!give_back(&mut mirror));
        assert!(mirror.has_next());
        assert_eq!(ask(&mut mirror), None);
    }
    assert!(compose(&mut mirror, false));
    assert_eq!(mirror.image(false), Some(&Shown(1, false)));

    mirror.hand_over(Shown(2, false));
    give_back(&mut mirror);
    assert!(!compose(&mut mirror, true), "the session is locked");
    assert_eq!(mirror.image(true), None);
    assert_eq!(ask(&mut mirror), Some(SOURCE));
}

/// An image of a color the mirror no longer shows is kept until its source's next scene, which
/// is asked for.
#[test]
fn an_image_that_no_longer_fits_is_kept_until_the_next_scene() {
    let mut mirror = mirror();
    mirror.hand_over(Shown(1, false));
    compose(&mut mirror, false);

    assert_eq!(mirror.ask_source(|_| false), Some(SOURCE));
    assert_eq!(mirror.ask_source(|_| false), None, "asked already");
    assert_eq!(mirror.image(false), Some(&Shown(1, false)));
}

#[test]
fn another_source_starts_anew() {
    let mut mirror = mirror();
    mirror.hand_over(Shown(1, false));
    compose(&mut mirror, false);
    mirror.follow(Some(SOURCE));
    assert!(mirror.image(false).is_some(), "the same source");

    mirror.follow(Some(HeadId(8)));
    assert_eq!(mirror.source(), Some(HeadId(8)));
    assert_eq!(mirror.image(false), None);
    mirror.follow(None);
    assert_eq!(ask(&mut mirror), None);
}

/// Its power, or an image that is composed, is nothing on the screen yet.
#[test]
fn an_image_is_on_the_screen_once_its_frame_flipped() {
    let around = Around::default();
    let mut mirror = mirror();
    let [before, lies] = [0, 640].map(|x| {
        let size = Size::new(640, 480).expect("a size");
        OutputFrame::new(Point::new(x, 0), size, Scale120::ONE, Transform::Normal).expect("a frame")
    });
    let frame = |mirror: &mut Mirror<Shown, Shown>, pictured| {
        mirror.drew(around, bool::then_some(pictured, lies));
        mirror.queued(false);
        mirror.flipped();
        mirror.pictured() == Some(lies)
    };
    assert!(mirror.pictured().is_none());
    assert!(!frame(&mut mirror, false), "black");
    mirror.drew(around, Some(lies));
    assert!(mirror.pictured().is_none(), "drawn");
    mirror.queued(false);
    assert!(mirror.pictured().is_none(), "queued");
    mirror.flipped();
    assert_eq!(mirror.pictured(), Some(lies));

    // A frame drawn before its source was laid out anew says how that lay.
    mirror.drew(around, Some(before));
    mirror.queued(false);
    mirror.drew(around, Some(lies));
    mirror.flipped();
    assert_eq!(mirror.pictured(), Some(before));

    // The flip of a frame from before it went dark, or of another source's image, is late.
    let ends: [fn(&mut Mirror<Shown, Shown>); 4] = [
        Mirror::went_dark,
        Mirror::forget,
        Mirror::laid_out_anew,
        |mirror| mirror.follow(Some(HeadId(8))),
    ];
    for end in ends {
        mirror.drew(around, Some(lies));
        mirror.queued(false);
        end(&mut mirror);
        assert!(mirror.pictured().is_none());
        mirror.flipped();
        assert!(mirror.pictured().is_none());
        // A frame that changes nothing is what is there.
        mirror.drew(around, Some(lies));
        mirror.unchanged(false);
        assert_eq!(mirror.pictured(), Some(lies));
        assert!(!frame(&mut mirror, false), "black again");
        assert!(frame(&mut mirror, true));
        // Its color is switched over black, without a scene of its own.
        mirror.queued(true);
        mirror.flipped();
        assert!(mirror.pictured().is_none());
        assert!(frame(&mut mirror, true));
    }
}
