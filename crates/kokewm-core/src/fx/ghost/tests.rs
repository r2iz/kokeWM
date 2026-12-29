// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: closed windows' ghosts (m4-plan 3 の 37, 4.4; ADR-006's M4 addendum on the release of
//! ghosts): drawn while their transition out runs, their image let go when it ends (or the
//! ghost ends early), and the outputs that drew one asking for the frame that erases it,
//! unless they are off, gone or redrawn whole; on both paths (`fx::both_paths`: J-6280).

use std::rc::Rc;
use std::time::Duration;

use koke_anim::Curve;
use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_time::MonoTime;

use crate::fx::both_paths::{Driven, driven, on_both_paths};
use crate::fx::{
    EffectKind, EffectParams, Fx, GhostPlace, InPlace, SurfaceKey, TransitionChoice, TransitionSpec,
};
use crate::input::OutputId;
use crate::wm::{Desk, WindowId};

mod squeezed;
mod turned;

const LEFT: OutputId = OutputId(1);
const RIGHT: OutputId = OutputId(2);

/// The ghosts' images: counted handles, to see when fx lets go of them.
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

/// The window's frame where it rested when it closed.
fn frame() -> Rect<f64, GlobalLogical> {
    rect(100.0, 50.0, 400.0, 300.0)
}

/// What its snapshot covers: the frame and a client-side shadow around it.
fn area() -> Rect<f64, GlobalLogical> {
    rect(90.0, 40.0, 420.0, 320.0)
}

/// The left output's area, which holds the window; the right one's, which does not.
fn output_area(output: OutputId) -> Rect<f64, GlobalLogical> {
    match output {
        LEFT => rect(0.0, 0.0, 1920.0, 1080.0),
        _ => rect(1920.0, 0.0, 1920.0, 1080.0),
    }
}

fn fade(ms: u64) -> TransitionChoice {
    TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Fade,
        duration: Duration::from_millis(ms),
        curve: Curve::wf_linear(),
        params: None,
    })
}

fn zoom(ms: u64) -> TransitionChoice {
    TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Zoom,
        duration: Duration::from_millis(ms),
        curve: Curve::wf_linear(),
        params: Some(EffectParams::Zoom { from_scale: 0.5 }),
    })
}

/// A quiet desktop: some frame long ago, nothing since.
fn quiet_desktop() -> Driven<Image> {
    let mut fx = Fx::new();
    fx.begin_frame(LEFT, at_ms(0));
    fx.begin_frame(RIGHT, at_ms(0));
    driven(fx, frame())
}

/// One frame of `output` at `target`: the ghosts it draws, as (image, drawn area, alpha).
fn frame_of(
    fx: &mut Fx<Image>,
    output: OutputId,
    target: MonoTime,
) -> Vec<(Image, Rect<f64, GlobalLogical>, f64)> {
    fx.begin_frame(output, target);
    fx.ghosts(output, Desk::Monitors, &output_area(output), target, true)
        .into_iter()
        .map(|g| (g.image.clone(), g.drawn, g.alpha))
        .collect()
}

/// Window 1, closed at `now` as `choice` says, with `image` as its ghost's image.
fn closed(fx: &mut Driven<Image>, choice: &TransitionChoice, now: MonoTime, image: &Image) {
    let ghost = fx
        .close(window(1), frame(), area(), choice, now)
        .expect("a ghost");
    fx.give_ghost_image(ghost, Some(image.clone()));
}

on_both_paths! {
#[test]
fn a_closed_window_is_drawn_as_its_ghost_until_its_transition_ends() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let image: Image = Rc::new("snapshot");
    closed(&mut fx, &fade(250), now, &image);

    let first = frame_of(&mut fx, LEFT, after(now, 7));
    assert_eq!(first.len(), 1, "drawn: {first:?}");
    let (_, drawn, alpha) = &first[0];
    assert_eq!(*drawn, area(), "a fade leaves it where it was");
    assert!(*alpha > 0.0 && *alpha < 1.0, "{alpha}");
    drop(first);
    assert!(fx.needs_frame(LEFT));
    assert!(
        frame_of(&mut fx, RIGHT, after(now, 7)).is_empty(),
        "not on the right"
    );
    assert!(!fx.needs_frame(RIGHT));

    let mut t = after(now, 7);
    while t < after(now, 250) {
        t = after(t, 16);
        let _ = frame_of(&mut fx, LEFT, t);
    }
    assert!(frame_of(&mut fx, LEFT, t).is_empty(), "ended at {t:?}");
    assert!(
        !fx.needs_frame(LEFT),
        "the frame that erased it was the last"
    );
    assert_eq!(
        Rc::strong_count(&image),
        1,
        "fx let go of its image at the first frame past its end"
    );
}
}

on_both_paths! {
#[test]
fn a_window_closed_at_once_leaves_no_ghost() {
    let mut fx: Driven<Image> = quiet_desktop();
    let now = at_ms(10_000);
    assert!(
        fx.close(window(1), frame(), area(), &TransitionChoice::AtOnce, now)
            .is_none()
    );
    assert!(frame_of(&mut fx, LEFT, after(now, 7)).is_empty());
    assert!(!fx.needs_frame(LEFT));
}
}

on_both_paths! {
/// The image comes once the renderer queued its snapshot: until then the ghost draws
/// nothing; one that could not be made ends the ghost.
#[test]
fn a_ghost_without_its_image_draws_nothing_and_goes_if_refused() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let ghost = fx
        .close(window(1), frame(), area(), &fade(250), now)
        .expect("a ghost");
    assert!(frame_of(&mut fx, LEFT, after(now, 7)).is_empty());
    assert!(!fx.needs_frame(LEFT));
    fx.give_ghost_image(ghost, None);
    fx.give_ghost_image(ghost, Some(Rc::new("too late")));
    assert!(frame_of(&mut fx, LEFT, after(now, 23)).is_empty(), "gone");
}
}

on_both_paths! {
/// Closing a window that is still opening goes on from its look of the moment: the ghost
/// starts where the window was drawn, not at rest, and as faint as its own opacity drew it.
#[test]
fn a_ghost_goes_on_from_the_window_running_transition() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.set_opacity(window(1), 0.1);
    fx.show(window(1), &zoom(400), now);
    fx.begin_frame(LEFT, after(now, 100));
    let opening = fx.sample(LEFT, window(1), frame(), after(now, 100));
    assert!(opening.drawn.width() < frame().width());

    let image: Image = Rc::new("snapshot");
    closed(&mut fx, &fade(250), after(now, 100), &image);
    let drawn = frame_of(&mut fx, LEFT, after(now, 100));
    assert_eq!(drawn.len(), 1);
    let (_, ghost, alpha) = &drawn[0];
    let ratio = opening.drawn.width() / frame().width();
    assert!(
        (ghost.width() - area().width() * ratio).abs() < 1e-6,
        "the snapshot's area scaled as the frame: {ghost:?} {ratio}"
    );
    assert!(
        (*alpha - opening.alpha).abs() < 1e-6,
        "{alpha} {}",
        opening.alpha
    );
}
}

on_both_paths! {
/// ADR-006 decision 8: a close told behind the simulation's time (a frame drew ahead) takes
/// effect there: its ghost runs its whole transition out from the simulation's time, not from
/// the time the close was told.
#[test]
fn a_window_closed_behind_the_simulations_time_ghosts_from_there() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    assert!(frame_of(&mut fx, LEFT, after(now, 450)).is_empty());
    let image: Image = Rc::new("snapshot");
    closed(&mut fx, &fade(400), after(now, 10), &image);

    let first = frame_of(&mut fx, LEFT, after(now, 460));
    assert_eq!(first.len(), 1, "drawn: {first:?}");
    let (_, _, alpha) = &first[0];
    assert!(
        (*alpha - 390.0 / 400.0).abs() < 1e-9,
        "10 ms into its fade: {alpha}"
    );
    drop(first);
    let mut t = after(now, 460);
    while t < after(now, 833) {
        t = after(t, 16);
        assert_eq!(frame_of(&mut fx, LEFT, t).len(), 1, "drawn at {t:?}");
    }
    assert_eq!(
        frame_of(&mut fx, LEFT, after(now, 849)).len(),
        1,
        "drawn until 400 ms past the simulation's time"
    );
    assert!(
        frame_of(&mut fx, LEFT, after(now, 850)).is_empty(),
        "ended there"
    );
}
}

on_both_paths! {
/// A zoom out maps the snapshot's area as the frame: scaled about the frame's middle.
#[test]
fn a_ghost_maps_its_area_as_the_window_frame() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let image: Image = Rc::new("snapshot");
    closed(&mut fx, &zoom(200), now, &image);
    let drawn = frame_of(&mut fx, LEFT, after(now, 100));
    let (_, ghost, _) = &drawn[0];
    let middle =
        |r: &Rect<f64, GlobalLogical>| (r.left() + r.width() / 2.0, r.top() + r.height() / 2.0);
    assert!(ghost.width() < area().width(), "{ghost:?}");
    let (fx_mid, fy_mid) = middle(&frame());
    let scale = ghost.width() / area().width();
    let expect_left = fx_mid + (area().left() - fx_mid) * scale;
    assert!((ghost.left() - expect_left).abs() < 1e-6, "{ghost:?}");
    assert!((ghost.top() - (fy_mid + (area().top() - fy_mid) * scale)).abs() < 1e-6);
}
}

on_both_paths! {
/// A closed window fades where it was shown alone: over a virtual output's place, or on it, it
/// is on no output of another desk, and it ends with its own.
#[test]
fn a_ghost_shows_on_the_outputs_of_its_window_s_desk_alone() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let shared = Desk::Virtual(RIGHT);
    let image: Image = Rc::new("shared");
    let ghost = fx
        .close_on(shared, window(1), frame(), area(), &fade(250), now)
        .expect("a ghost");
    fx.give_ghost_image(ghost, Some(image.clone()));
    let at = after(now, 7);
    assert!(frame_of(&mut fx, LEFT, at).is_empty(), "not on a monitor");
    let over = output_area(LEFT);
    assert!(fx.ghosts(LEFT, Desk::Virtual(LEFT), &over, at, true).is_empty());
    assert_eq!(fx.ghosts(RIGHT, shared, &over, at, true).len(), 1);

    let monitors: Image = Rc::new("a monitor's");
    closed(&mut fx, &fade(250), now, &monitors);
    fx.end_ghosts_of(shared);
    assert_eq!(Rc::strong_count(&image), 1, "let go at once");
    let drawn = frame_of(&mut fx, LEFT, at);
    assert_eq!(drawn.len(), 1, "the monitors' goes on");
}
}

on_both_paths! {
/// m4-plan 3 の 37: the image goes as soon as the ghost ends (the session locked, the
/// device lost); the outputs that showed it ask for the frame that erases it, and that
/// frame is their last.
#[test]
fn an_output_that_showed_an_ended_ghost_needs_the_frame_that_erases_it() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let image: Image = Rc::new("snapshot");
    closed(&mut fx, &fade(250), now, &image);
    assert_eq!(frame_of(&mut fx, LEFT, after(now, 7)).len(), 1);
    fx.end_ghosts();
    assert_eq!(Rc::strong_count(&image), 1, "let go at once");
    assert!(fx.needs_frame(LEFT), "what it shows must be erased");
    assert!(!fx.needs_frame(RIGHT), "showed nothing");
    assert!(frame_of(&mut fx, LEFT, after(now, 23)).is_empty());
    assert!(!fx.needs_frame(LEFT), "erased");
}
}

on_both_paths! {
/// An output that is off, gone or redrawn whole does not wait for the frame that erases
/// what it showed of a ghost.
#[test]
fn a_cleared_output_does_not_wait_for_its_erasing_frame() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let image: Image = Rc::new("snapshot");
    closed(&mut fx, &fade(250), now, &image);
    assert_eq!(frame_of(&mut fx, LEFT, after(now, 7)).len(), 1);
    fx.output_cleared(LEFT);
    assert!(!fx.needs_frame(LEFT), "the running ghost's mark goes");
    fx.end_ghosts();
    assert!(!fx.needs_frame(LEFT), "it left nothing there");

    let image: Image = Rc::new("another");
    closed(&mut fx, &fade(250), after(now, 30), &image);
    assert_eq!(frame_of(&mut fx, LEFT, after(now, 39)).len(), 1);
    fx.end_ghosts();
    assert!(fx.needs_frame(LEFT));
    fx.output_cleared(LEFT);
    assert!(!fx.needs_frame(LEFT), "the leftover goes");
}
}

on_both_paths! {
/// A jump of the simulation (the outputs were off, a wake) ends every ghost.
#[test]
fn a_jump_ends_every_ghost() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let image: Image = Rc::new("snapshot");
    closed(&mut fx, &fade(250), now, &image);
    assert_eq!(frame_of(&mut fx, LEFT, after(now, 7)).len(), 1);
    let back = after(now, 7 + 300);
    assert!(frame_of(&mut fx, LEFT, back).is_empty());
    assert_eq!(Rc::strong_count(&image), 1);
    assert!(!fx.needs_frame(LEFT));
}
}

on_both_paths! {
/// J-1037: the renderer dropped the copy of a ghost's snapshot (it could not record it, or
/// what it read): the ghosts whose images hold such a copy end, at once, as if their images
/// could not be made; the outputs that showed them erase them. The others go on.
#[test]
fn a_ghost_whose_image_was_dropped_ends() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let dropped: Image = Rc::new("dropped");
    let kept: Image = Rc::new("kept");
    closed(&mut fx, &fade(250), now, &dropped);
    let other = fx
        .close(window(2), frame(), area(), &fade(250), now)
        .expect("a ghost");
    fx.give_ghost_image(other, Some(kept.clone()));
    assert_eq!(frame_of(&mut fx, LEFT, after(now, 7)).len(), 2);

    fx.lose_images(|image| **image == "dropped");

    assert_eq!(Rc::strong_count(&dropped), 1, "its image goes at once");
    assert!(fx.needs_frame(LEFT), "what it showed must be erased");
    let drawn = frame_of(&mut fx, LEFT, after(now, 23));
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    assert_eq!(*drawn[0].0, "kept");
}
}

on_both_paths! {
/// The ghost of a window the user made faint (m4-plan E15) starts as faint as the window was
/// drawn the moment before, not whole.
#[test]
fn a_ghost_starts_at_its_window_opacity() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.set_opacity(window(1), 0.1);
    fx.begin_frame(LEFT, now);
    let before = fx.sample(LEFT, window(1), frame(), now);
    assert!((before.alpha - 0.1).abs() < 1e-9, "{}", before.alpha);

    let image: Image = Rc::new("snapshot");
    closed(&mut fx, &fade(250), now, &image);
    fx.forget(window(1));
    let drawn = frame_of(&mut fx, LEFT, now);
    assert_eq!(drawn.len(), 1);
    let (_, _, alpha) = &drawn[0];
    assert!((*alpha - before.alpha).abs() < 1e-9, "{alpha}");
    let later = frame_of(&mut fx, LEFT, after(now, 125));
    let (_, _, alpha) = &later[0];
    assert!(
        (*alpha - 0.05).abs() < 1e-9,
        "fades out from there: {alpha}"
    );
}
}

on_both_paths! {
/// A window the fast switcher dims (m4-plan E14) that closes starts its ghost at that dim
/// alpha; the one it shows whole starts whole.
#[test]
fn a_ghost_starts_at_the_alpha_in_place_of_its_window() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    fx.set_in_place(Some(InPlace {
        alphas: [(window(1), 0.7)].into(),
        front: Some(window(2)),
    }));
    fx.begin_frame(LEFT, now);
    let before = fx.sample(LEFT, window(1), frame(), now);
    assert!((before.alpha - 0.7).abs() < 1e-9, "{}", before.alpha);

    let image: Image = Rc::new("snapshot");
    closed(&mut fx, &fade(250), now, &image);
    let drawn = frame_of(&mut fx, LEFT, now);
    let (_, _, alpha) = &drawn[0];
    assert!((*alpha - 0.7).abs() < 1e-9, "dimmed: {alpha}");

    fx.end_ghosts();
    fx.set_in_place(Some(InPlace {
        alphas: [(window(2), 0.7)].into(),
        front: Some(window(1)),
    }));
    closed(&mut fx, &fade(250), after(now, 30), &image);
    let drawn = frame_of(&mut fx, LEFT, after(now, 30));
    let (_, _, alpha) = &drawn[0];
    assert!(
        (*alpha - 1.0).abs() < 1e-9,
        "the chosen one is whole: {alpha}"
    );
}
}

on_both_paths! {
/// m4-plan E4: a panel of the overlay layer fades out from its last contents as it unmaps,
/// whatever the effect of the transition; its ghost is drawn among the overlay panels, not
/// among the windows.
#[test]
fn a_surface_fades_out_as_a_ghost_of_its_own_place() {
    let mut fx = quiet_desktop();
    let now = at_ms(10_000);
    let image: Image = Rc::new("panel");
    let ghost = fx
        .fade_out(SurfaceKey(7), Desk::Monitors, area(), &zoom(250), now)
        .expect("a ghost");
    fx.give_ghost_image(ghost, Some(image.clone()));
    fx.begin_frame(LEFT, after(now, 125));
    let drawn = fx.ghosts(LEFT, Desk::Monitors, &output_area(LEFT), after(now, 125), true);
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0].place, GhostPlace::Surface);
    assert_eq!(
        drawn[0].drawn,
        area(),
        "a fade, though the transition said zoom"
    );
    assert!((drawn[0].alpha - 0.5).abs() < 0.05, "{}", drawn[0].alpha);
    drop(drawn);
    assert!(
        fx.fade_out(SurfaceKey(8), Desk::Monitors, area(), &TransitionChoice::AtOnce, now)
            .is_none()
    );

    let mut fx = quiet_desktop();
    closed(&mut fx, &fade(250), now, &image);
    fx.begin_frame(LEFT, after(now, 7));
    let drawn = fx.ghosts(LEFT, Desk::Monitors, &output_area(LEFT), after(now, 7), true);
    assert_eq!(drawn[0].place, GhostPlace::Window);
}
}

on_both_paths! {
/// S3-5: what fx has under way, as kokewm logs it at a device loss: the ghosts, the windows
/// that cross-fade (seeded too) and those that wobble; ending the images (the loss) ends the
/// ghosts and the crossfades, not the wobbles.
#[test]
fn what_is_under_way_counts_the_ghosts_crossfades_and_wobbles() {
    use koke_anim::WobblyParams;
    use koke_geom::Scale120;

    use crate::fx::UnderWay;

    let mut fx = quiet_desktop();
    assert_eq!(fx.under_way(), UnderWay::default());
    let now = at_ms(10_000);
    let image: Image = Rc::new("snapshot");
    closed(&mut fx, &fade(5_000), now, &image);
    let fade_in = TransitionSpec {
        effect: EffectKind::Crossfade,
        duration: Duration::from_millis(300),
        curve: Curve::Linear,
        params: None,
    };
    let seed = fx
        .seed_crossfade(window(2), frame(), &fade_in, now)
        .expect("a crossfade");
    fx.give_crossfade_image(seed, Some(image.clone()));
    fx.grab(
        window(3),
        &crate::fx::SimulationChoice::BuiltIn(WobblyParams::WAYFIRE),
        frame(),
        Scale120::ONE,
        Point::new(120.0, 60.0),
        now,
    );
    assert_eq!(
        fx.under_way(),
        UnderWay {
            ghosts: 1,
            crossfades: 1,
            wobbling: 1,
        }
    );

    fx.end_images();
    assert_eq!(
        fx.under_way(),
        UnderWay {
            ghosts: 0,
            crossfades: 0,
            wobbling: 1,
        }
    );
}
}

on_both_paths! {
/// A close that moves, scales and fades a window where it is asks nothing of the output beside.
#[test]
fn a_ghost_that_stays_asks_nothing_of_the_output_beside() {
    let image: Image = Rc::new("snapshot");
    let zap = TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Zap,
        duration: Duration::from_millis(250),
        curve: Curve::wf_linear(),
        params: None,
    });
    for choice in [fade(250), zoom(250), zap] {
        for rotation in [0.0, 0.4] {
            let mut fx = quiet_desktop();
            fx.set_rotation(window(1), rotation);
            let now = at_ms(10_000);
            closed(&mut fx, &choice, now, &image);
            assert_eq!(frame_of(&mut fx, LEFT, now).len(), 1);
            assert!(frame_of(&mut fx, RIGHT, now).is_empty());
            assert!(!fx.needs_frame(RIGHT), "{choice:?}, turned by {rotation}");
        }
    }
}
}

on_both_paths! {
/// A window minimized into the other output's taskbar and closed there comes back over its own
/// output, where none of it is yet: that output draws on for it.
#[test]
fn a_ghost_that_comes_back_from_a_taskbar_is_drawn_on_the_output_it_comes_to() {
    let image: Image = Rc::new("snapshot");
    let now = at_ms(10_000);
    let mut fx = quiet_desktop();
    let into = TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Squeezimize,
        duration: Duration::from_millis(250),
        curve: Curve::wf_linear(),
        params: Some(EffectParams::Squeezimize {
            target: Some(rect(2500.0, 1040.0, 60.0, 40.0)),
        }),
    });
    fx.hide(window(1), &into, now);
    let mid = after(now, 249);
    assert!(frame_of(&mut fx, LEFT, mid).is_empty());
    closed(&mut fx, &fade(250), mid, &image);
    let there = frame_of(&mut fx, RIGHT, mid).len();
    let here = frame_of(&mut fx, LEFT, mid).len();
    assert_eq!((there, here), (1, 0), "all of it in the taskbar");
    let mut came = 0;
    for ms in (16..400).step_by(16) {
        for output in [LEFT, RIGHT] {
            if fx.needs_frame(output) {
                let drawn = frame_of(&mut fx, output, after(mid, ms)).len();
                came += if output == LEFT { drawn } else { 0 };
            }
        }
    }
    assert!(came > 4, "it came back: {came}");
    assert!(!fx.needs_frame(LEFT) && !fx.needs_frame(RIGHT), "and ended");
}
}

on_both_paths! {
/// The gate holds the bend back while all of the ghost is in the other output's taskbar: from the
/// next frame on the ghost is drawn where its window rests, by that output, and the other erases
/// what it showed.
#[test]
fn a_ghost_held_back_its_bend_is_drawn_where_its_window_rests() {
    let image: Image = Rc::new("snapshot");
    let now = at_ms(10_000);
    let mut fx = quiet_desktop();
    let into = TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Squeezimize,
        duration: Duration::from_millis(250),
        curve: Curve::wf_linear(),
        params: Some(EffectParams::Squeezimize {
            target: Some(rect(2500.0, 1040.0, 60.0, 40.0)),
        }),
    });
    fx.hide(window(1), &into, now);
    let mid = after(now, 249);
    closed(&mut fx, &fade(250), mid, &image);
    let mut drawn = |t: MonoTime, bends: bool| {
        [LEFT, RIGHT].map(|output| {
            fx.begin_frame(output, t);
            fx.ghosts(output, Desk::Monitors, &output_area(output), t, bends).len()
        })
    };
    assert_eq!(drawn(mid, true), [0, 1], "all of it in the taskbar");
    assert_eq!(drawn(after(mid, 16), false), [1, 0], "held back");
    assert!(fx.needs_frame(LEFT));
}
}
