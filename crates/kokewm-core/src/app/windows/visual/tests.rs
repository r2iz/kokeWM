// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the windows as fx draws them on the outputs (ADR-027 decisions 1, 2, 7; m4-plan N3):
//! the identity as the plain surfaces, effect elements named per output and target, popups
//! as they are, and the frames an animation asks for until its end.

use std::time::Duration;

use koke_anim::Curve;
use koke_geom::{Point, Rect, Scale120};
use koke_time::{Clock as _, MonoTime};
use smithay::backend::renderer::element::{Element, Id, Kind};
use smithay::utils::{Physical, Rectangle};

use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::policy::bridge::Effect;
use crate::app::presentation::{FrameId, Redraw};
use crate::app::transitions::{
    Animation, AnimationCurve, AnimationEffect, TransitionChoice as AppChoice, TransitionTarget,
};
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::{OutputElement, SceneLayer, SceneSnapshot};
use crate::fx::{EffectKind, EffectParams, TransitionChoice, TransitionDefaults, TransitionSpec};
use crate::input::OutputId;
use crate::testkit::client::{ClientToplevel, PopupParent, PopupSpec, ShmContents, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::RecordingRenderer;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

mod awaited;

/// A 60 Hz refresh, near enough.
const REFRESH: Duration = Duration::from_millis(16);

fn now() -> MonoTime {
    MonotonicClock.now()
}

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("a time")
}

fn fade(ms: u64) -> TransitionSpec {
    TransitionSpec {
        effect: EffectKind::Fade,
        duration: Duration::from_millis(ms),
        curve: Curve::wf_linear(),
        params: None,
    }
}

fn zoom(ms: u64) -> TransitionChoice {
    TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Zoom,
        duration: Duration::from_millis(ms),
        curve: Curve::wf_linear(),
        params: Some(EffectParams::Zoom { from_scale: 0.5 }),
    })
}

/// Defaults where opening and minimizing fade over `ms`.
fn fading(ms: u64) -> TransitionDefaults {
    let mut defaults = TransitionDefaults::AT_ONCE;
    defaults.set(crate::fx::Trigger::Open, Some(fade(ms)));
    defaults.set(crate::fx::Trigger::Minimize, Some(fade(ms)));
    defaults
}

fn windows(fixture: &Fixture) -> Vec<WindowId> {
    fixture.state().windows().iter().map(|(id, _)| id).collect()
}

/// The elements of output `id`'s scene for `target`, drawn with `cache`.
fn elements(
    fixture: &mut Fixture,
    id: OutputId,
    target: MonoTime,
    cache: &mut OverlayCache,
) -> (SceneSnapshot, Vec<OutputElement<RecordingRenderer>>) {
    let scene = fixture.state_mut().scene_at(id, target);
    let frame = fixture
        .state()
        .output_frame(id)
        .expect("the output's frame");
    let placed = output_elements(&mut RecordingRenderer::new(), &scene, &frame, cache)
        .expect("the elements");
    assert!(placed.unplaced.is_empty(), "{:?}", placed.unplaced);
    (scene, placed.elements)
}

/// The surfaces' and effects' elements (not the cursor), front to back.
fn drawn(elements: &[OutputElement<RecordingRenderer>]) -> Vec<&OutputElement<RecordingRenderer>> {
    elements
        .iter()
        .filter(|e| {
            matches!(
                e,
                OutputElement::Surface(_) | OutputElement::Effect(_) | OutputElement::Plane(_)
            )
        })
        .collect()
}

/// Draws a frame of output `id` for `target`, which it submits, and says whether it asks
/// for another.
fn draw(fixture: &mut Fixture, id: OutputId, target: MonoTime) -> (SceneSnapshot, bool) {
    let scene = fixture.state_mut().scene_at(id, target);
    fixture.state_mut().take_redraw();
    let frame = FrameId(target.since_origin().as_nanos() as u64);
    fixture
        .state_mut()
        .output_redrawn(id, Redraw::Submitted(frame));
    let asks = fixture.state_mut().take_redraw().animating.contains(&id);
    (scene, asks)
}

#[test]
fn an_identity_window_is_drawn_as_its_plain_surfaces() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let output = fixture.output_id();

    let (scene, elements) = elements(&mut fixture, output, now(), &mut OverlayCache::new());

    let [window] = scene.windows.as_slice() else {
        panic!("one window: {:?}", scene.windows);
    };
    assert!(window.visual.is_none(), "{:?}", window.visual);
    let [OutputElement::Surface(surface)] = drawn(&elements).as_slice() else {
        panic!("one plain surface: {elements:?}");
    };
    // Plain: a scanout candidate only where the plane policy offers it (m5a-tables 1.3).
    assert_eq!(surface.kind(), Kind::Unspecified);
}

#[test]
fn an_animated_window_is_drawn_by_effect_elements_named_per_output_and_target() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let [a, b] = windows(&fixture)[..] else {
        panic!("two windows");
    };
    // Both windows span the outputs' border at x = 1280.
    for (id, y) in [(a, 100.0), (b, 300.0)] {
        let size = fixture.state().windows().rect(id).expect("placed").size();
        let rect = Rect::new(Point::new(1250.0, y), size).expect("a rect");
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, rect)));
    }
    let plain: Vec<Id> = {
        let (_, elements) = elements(&mut fixture, OutputId(1), now(), &mut OverlayCache::new());
        drawn(&elements).iter().map(|e| e.id().clone()).collect()
    };
    let start = now();
    for id in [a, b] {
        fixture.state_mut().fx_mut().show(id, &zoom(400), start);
    }
    let output_ids = fixture.output_ids();
    let mut caches: Vec<OverlayCache> = output_ids.iter().map(|_| OverlayCache::new()).collect();

    let mut ids = Vec::new();
    for frame in 1..=2 {
        let target = after(start, REFRESH * frame);
        let mut per_output = Vec::new();
        for (output, cache) in output_ids.iter().zip(&mut caches) {
            let (_, elements) = elements(&mut fixture, *output, target, cache);
            let effects: Vec<(Id, f32)> = drawn(&elements)
                .iter()
                .map(|e| {
                    assert!(matches!(e, OutputElement::Plane(_)), "{e:?}");
                    assert_eq!(e.kind(), Kind::Unspecified);
                    (e.id().clone(), e.alpha())
                })
                .collect();
            assert_eq!(effects.len(), 2, "both windows on {output:?}: {effects:?}");
            assert!(
                effects
                    .iter()
                    .all(|(_, alpha)| *alpha > 0.0 && *alpha < 1.0)
            );
            per_output.push(effects.into_iter().map(|(id, _)| id).collect::<Vec<Id>>());
        }
        ids.push(per_output);
    }

    let first = &ids[0];
    let everyone: Vec<&Id> = first.iter().flatten().collect();
    for (i, x) in everyone.iter().enumerate() {
        assert!(!plain.contains(x), "an effect is not the plain surface's");
        for y in &everyone[i + 1..] {
            assert_ne!(x, y, "one id per output and target: {first:?}");
        }
    }
    assert_eq!(
        ids[0], ids[1],
        "an output keeps its effects' ids across frames"
    );
}

#[test]
fn the_popups_of_an_animated_window_are_drawn_as_they_are() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    map_menu(&mut fixture, &mut client, toplevel);
    let output = fixture.output_id();
    let [id] = windows(&fixture)[..] else {
        panic!("one window");
    };
    let (_, plain) = elements(&mut fixture, output, now(), &mut OverlayCache::new());
    let plain: Vec<(Id, Rectangle<i32, Physical>)> = drawn(&plain)
        .iter()
        .map(|e| (e.id().clone(), e.geometry(1.0.into())))
        .collect();
    let [popup, surface] = plain.as_slice() else {
        panic!("a popup and its window: {plain:?}");
    };

    let start = now();
    fixture.state_mut().fx_mut().show(id, &zoom(400), start);
    let (_, animated) = elements(
        &mut fixture,
        output,
        after(start, REFRESH),
        &mut OverlayCache::new(),
    );

    let animated = drawn(&animated);
    let [OutputElement::Surface(menu), OutputElement::Plane(window)] = animated.as_slice() else {
        panic!("the popup in front of the window's effect: {animated:?}");
    };
    assert_eq!((menu.id(), menu.geometry(1.0.into())), (&popup.0, popup.1));
    assert_eq!(menu.alpha(), 1.0);
    let scaled = window.geometry(1.0.into());
    assert!(
        scaled.size.w < surface.1.size.w && scaled.size.h < surface.1.size.h,
        "{scaled:?} vs {:?}",
        surface.1
    );
}

#[test]
fn outputs_draw_the_same_looks_in_any_order() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let [id] = windows(&fixture)[..] else {
        panic!("one window");
    };
    let size = fixture.state().windows().rect(id).expect("placed").size();
    let rect = Rect::new(Point::new(1250.0, 100.0), size).expect("a rect");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect)));
    let start = now();
    fixture.state_mut().fx_mut().show(id, &zoom(400), start);
    fixture.state_mut().fx_mut().grab(
        id,
        &crate::fx::SimulationChoice::None,
        rect,
        Scale120::ONE,
        Point::new(1260.0, 110.0),
        start,
    );
    let (left, right) = (OutputId(1), OutputId(2));
    let (t_left, t_right) = (after(start, REFRESH), after(start, REFRESH * 2));
    let look = |fixture: &mut Fixture, output, target| {
        let scene = fixture.state_mut().scene_at(output, target);
        scene
            .windows
            .iter()
            .map(|w| w.visual.clone())
            .collect::<Vec<_>>()
    };

    let left_first = [
        look(&mut fixture, left, t_left),
        look(&mut fixture, right, t_right),
    ];
    let right_first = [
        look(&mut fixture, right, t_right),
        look(&mut fixture, left, t_left),
    ];

    assert_eq!(left_first[0], right_first[1]);
    assert_eq!(left_first[1], right_first[0]);
    assert!(left_first.iter().flatten().all(Option::is_some));
}

#[test]
fn an_opening_window_is_drawn_to_its_end_without_a_commit() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().set_transition_defaults(fading(100));
    let output = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let start = now();

    let mut frames = Vec::new();
    for k in 1..=20 {
        let (scene, asks) = draw(&mut fixture, output, after(start, REFRESH * k));
        let visual = scene.windows[0].visual.clone();
        frames.push((visual.map(|v| v.alpha), asks));
        if !asks {
            break;
        }
    }

    let (first_alpha, first_asks) = frames[0];
    assert!(
        first_alpha.is_some_and(|a| a < 1.0) && first_asks,
        "{frames:?}"
    );
    assert_eq!(frames.last(), Some(&(None, false)), "{frames:?}");
    assert!(frames.len() <= 8, "the fade ends after 100 ms: {frames:?}");
    assert!(
        frames[..frames.len() - 1]
            .iter()
            .all(|(a, asks)| a.is_some() && *asks),
        "{frames:?}"
    );
}

#[test]
fn a_minimized_window_is_drawn_until_its_transition_ends() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    fixture.state_mut().set_transition_defaults(fading(100));
    let output = fixture.output_id();
    let [id] = windows(&fixture)[..] else {
        panic!("one window");
    };

    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMinimized(id, true)));
    let start = now();

    let mut frames = Vec::new();
    for k in 1..=20 {
        let (scene, asks) = draw(&mut fixture, output, after(start, REFRESH * k));
        let alphas: Vec<Option<f64>> = scene
            .windows
            .iter()
            .map(|w| w.visual.as_ref().map(|v| v.alpha))
            .collect();
        frames.push((alphas, asks));
        if !asks {
            break;
        }
    }

    let (first, first_asks) = &frames[0];
    assert!(
        matches!(first.as_slice(), [Some(a)] if *a < 1.0) && *first_asks,
        "drawn as it fades: {frames:?}"
    );
    assert_eq!(frames.last(), Some(&(Vec::new(), false)), "{frames:?}");
    assert!(frames.len() <= 8, "{frames:?}");
}

#[test]
fn a_released_wobbly_window_is_drawn_until_it_rests() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let output = fixture.output_id();
    let [id] = windows(&fixture)[..] else {
        panic!("one window");
    };
    let rect = fixture.state().windows().rect(id).expect("placed");
    let start = now();
    let fx = fixture.state_mut().fx_mut();
    fx.grab(
        id,
        &crate::fx::SimulationChoice::BuiltIn(koke_anim::WobblyParams::WAYFIRE),
        rect,
        Scale120::ONE,
        Point::new(5.0, 5.0),
        start,
    );
    fx.release(id, after(start, Duration::from_millis(1)));

    let mut frames = 0;
    let last = loop {
        frames += 1;
        let (scene, asks) = draw(&mut fixture, output, after(start, REFRESH * frames));
        if frames == 1 {
            assert!(asks, "it wobbles");
        }
        if !asks {
            break scene;
        }
        assert!(frames < 60 * 4, "it rests within 3 s");
    };

    assert!(
        last.windows[0].visual.is_none(),
        "{:?}",
        last.windows[0].visual
    );
}

/// ADR-027 decision 7: frames are asked for by the frames drawn; while no output draws
/// (every output off), nothing asks; the first frame after a long gap jumps to the end.
#[test]
fn no_frame_is_asked_for_while_no_output_draws_and_the_next_jumps_to_the_end() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().set_transition_defaults(fading(400));
    let output = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let start = now();
    let (_, asks) = draw(&mut fixture, output, after(start, REFRESH));
    assert!(asks);

    // The outputs are off: no frame is drawn.
    fixture.state_mut().take_redraw();
    assert!(fixture.state_mut().take_redraw().animating.is_empty());

    let (scene, asks) = draw(&mut fixture, output, after(start, Duration::from_secs(2)));
    assert!(
        scene.windows[0].visual.is_none(),
        "{:?}",
        scene.windows[0].visual
    );
    assert!(!asks);
}

/// m4-plan 4.8: the scene picks the lock first; nothing of the desktop's windows is in it.
#[test]
fn a_locked_scene_has_no_windows() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().set_transition_defaults(fading(400));
    let output = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let mut locker = fixture.connect().expect("a client");
    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");

    let (scene, asks) = draw(&mut fixture, output, after(now(), REFRESH));

    assert!(scene.lock.is_some());
    assert!(scene.windows.is_empty(), "{:?}", scene.windows.len());
    assert!(!asks, "nothing animates under the lock");
}

/// J-865 (ADR-027 decision 7): a frame that drew a window in motion but showed nothing new
/// (`Redraw::Unchanged`: the window moves behind an opaque one) asks for the next frame at the
/// output's next refresh, as a frame callback waits for it, and not at once for the same
/// target (a vblank clock without a pending flip would draw it again at once, and so on until
/// the target passed).
#[test]
fn an_unchanged_frame_in_motion_asks_for_the_next_refresh_not_at_once() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().set_transition_defaults(fading(400));
    let output = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let start = now();
    fixture.state_mut().scene_at(output, after(start, REFRESH));
    fixture.state_mut().take_redraw();

    fixture
        .state_mut()
        .output_redrawn(output, Redraw::Unchanged);

    let requests = fixture.state_mut().take_redraw();
    assert!(
        !requests.animating.contains(&output),
        "not at once: {requests:?}"
    );
    assert!(
        requests.frame_callbacks.contains(&output),
        "at the next refresh: {requests:?}"
    );
    // The output's clock answers at its next refresh.
    fixture
        .state_mut()
        .send_frame_callbacks(output, after(start, REFRESH * 2), Some(REFRESH));
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .animating
            .contains(&output),
        "the next frame is asked for then"
    );
    fixture
        .state_mut()
        .send_frame_callbacks(output, after(start, REFRESH * 3), Some(REFRESH));
    assert!(
        !fixture
            .state_mut()
            .take_redraw()
            .animating
            .contains(&output),
        "once"
    );
}

/// The policy's transition `choice` as the bridge says it.
fn declared_zoom(ms: u64) -> AppChoice {
    AppChoice::Declared(Animation {
        effect: AnimationEffect::Zoom {
            from_scale: Some(0.5),
        },
        duration: Duration::from_millis(ms),
        curve: AnimationCurve::Linear,
    })
}

/// m4-plan V3 and N3 (J-890): the policy's own transition of an opening (`ManageReply.open`)
/// comes before the configuration's: an explicit none opens at once, nothing said takes the
/// configured fade, a declared zoom zooms.
#[test]
fn the_policys_open_transition_comes_before_the_configured_one() {
    for (choice, looks) in [
        (AppChoice::AtOnce, "at once"),
        (AppChoice::Configured, "fade"),
        (declared_zoom(400), "zoom"),
    ] {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().set_transition_defaults(fading(400));
        let output = fixture.output_id();
        let mut client = fixture.connect().expect("a client");
        let toplevel = client.create_toplevel().expect("a toplevel");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let [id] = windows(&fixture)[..] else {
            panic!("one window");
        };
        fixture.state_mut().apply_effect(Effect::Transition(
            TransitionTarget::Open(id),
            choice.clone(),
        ));
        client
            .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
            .expect("mapped");
        fixture.roundtrip(&mut client).expect("a roundtrip");

        let scene = fixture.state_mut().scene_at(output, after(now(), REFRESH));

        let visual = scene.windows[0].visual.clone();
        match looks {
            "at once" => assert!(visual.is_none(), "{choice:?}: {visual:?}"),
            "fade" => assert!(
                visual
                    .as_ref()
                    .is_some_and(|v| v.drawn == v.rest && v.alpha < 1.0),
                "{choice:?}: {visual:?}"
            ),
            _ => assert!(
                visual
                    .as_ref()
                    .is_some_and(|v| v.drawn.width() < v.rest.width()),
                "{choice:?}: {visual:?}"
            ),
        }
    }
}

/// m4-plan 4.6: a minimize the policy commands with an explicit none hides the window at
/// once, though the configuration fades it.
#[test]
fn the_policys_minimize_transition_comes_before_the_configured_one() {
    for (choice, drawn) in [(AppChoice::AtOnce, 0), (AppChoice::Configured, 1)] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        fixture.map_toplevel(&mut client).expect("a toplevel");
        fixture.state_mut().set_transition_defaults(fading(400));
        let output = fixture.output_id();
        let [id] = windows(&fixture)[..] else {
            panic!("one window");
        };

        fixture.state_mut().apply_effect(Effect::Transition(
            TransitionTarget::Minimize(id),
            choice.clone(),
        ));
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::SetMinimized(id, true)));

        let scene = fixture.state_mut().scene_at(output, after(now(), REFRESH));
        assert_eq!(scene.windows.len(), drawn, "{choice:?}");
    }
}

/// m4-plan E4: a panel of the overlay layer fades in as it maps (Wayfire's `fade_duration =
/// 250ms circle`, `fade_enabled_for = type equals "overlay"`), drawn frame after frame without
/// a commit; a panel of another layer maps at once.
#[test]
fn an_overlay_panel_fades_in_and_other_panels_map_at_once() {
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;

    use crate::testkit::client::LayerSpec;

    let mut fixture = Fixture::new().expect("a fixture");
    let output = fixture.output_id();
    // The first frame, before the configuration's animations: no start's fade.
    draw(&mut fixture, output, now());
    fixture.state_mut().animate_as_configured();
    let mut client = fixture.connect().expect("a client");
    let launcher = client
        .create_layer_surface(&LayerSpec::centered(
            Layer::Overlay,
            (200, 100),
            KeyboardInteractivity::None,
        ))
        .expect("a launcher");
    let panel = client
        .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 30))
        .expect("a panel");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_layer_and_attach(launcher).expect("mapped");
    client.ack_layer_and_attach(panel).expect("mapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let start = now();

    let alphas = |scene: &SceneSnapshot| -> Vec<(SceneLayer, f64)> {
        scene.layers.iter().map(|l| (l.layer, l.alpha)).collect()
    };
    let (first, asks) = draw(&mut fixture, output, after(start, REFRESH));
    let first = alphas(&first);
    assert!(asks, "it fades");
    assert!(
        matches!(first.as_slice(), [(SceneLayer::Overlay, a), (SceneLayer::Top, top)] if *a > 0.0 && *a < 1.0 && *top == 1.0),
        "{first:?}"
    );
    let mut frames = 1;
    let last = loop {
        frames += 1;
        let (scene, asks) = draw(&mut fixture, output, after(start, REFRESH * frames));
        if !asks {
            break alphas(&scene);
        }
        assert!(frames < 30, "it ends after 250 ms");
    };
    assert_eq!(last, [(SceneLayer::Overlay, 1.0), (SceneLayer::Top, 1.0)]);
    assert!(frames >= 15, "250 ms of frames: {frames}");
}

/// m4-plan E4: kokeWM's start fades the outputs in from black (Wayfire's `startup_duration =
/// 600ms linear`): a cover over everything but the cursor, opaque at the first frame and gone
/// at 600 ms; the frames are asked for until then.
#[test]
fn the_start_fades_in_from_black() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().animate_as_configured();
    let output = fixture.output_id();
    let start = now();

    let cover = |scene: &SceneSnapshot| scene.fade.as_ref().map(|f| f.alpha);
    let (first, asks) = draw(&mut fixture, output, start);
    assert_eq!(cover(&first), Some(1.0));
    assert!(asks);
    let mut last = None;
    for k in 1..=40 {
        let (scene, asks) = draw(&mut fixture, output, after(start, REFRESH * k));
        if k * 16 == 304 {
            let alpha = cover(&scene).expect("a cover");
            assert!((alpha - (1.0 - 304.0 / 600.0)).abs() < 1e-6, "{alpha}");
        }
        if !asks {
            last = Some((k, cover(&scene)));
            break;
        }
    }
    let (k, at_end) = last.expect("the fade ends");
    assert_eq!(at_end, None);
    assert!((37..=39).contains(&k), "600 ms: {k} frames");
}

/// m4-plan E1: with the configuration's defaults (Wayfire's zoom 400 ms circle), a window
/// that opens is drawn on a plane scaled about its frame's middle at its alpha, frame after
/// frame without a commit, and at its end as its plain surface (a candidate for scanout);
/// then no frame is asked for.
#[test]
fn wayfires_opening_zooms_a_window_on_a_plane_to_its_plain_surface() {
    let mut fixture = Fixture::new().expect("a fixture");
    let output = fixture.output_id();
    draw(&mut fixture, output, now());
    fixture.state_mut().animate_as_configured();
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let [id] = windows(&fixture)[..] else {
        panic!("one window");
    };
    let rest = fixture.state().windows().rect(id).expect("placed");
    let middle = (
        rest.left() + rest.width() / 2.0,
        rest.top() + rest.height() / 2.0,
    );
    let start = now();
    let mut cache = OverlayCache::new();

    let mut frames = 0;
    let last = loop {
        frames += 1;
        let target = after(start, REFRESH * frames);
        let (_, elements) = elements(&mut fixture, output, target, &mut cache);
        fixture.state_mut().take_redraw();
        fixture
            .state_mut()
            .output_redrawn(output, Redraw::Submitted(FrameId(frames.into())));
        let asks = fixture
            .state_mut()
            .take_redraw()
            .animating
            .contains(&output);
        let drawn: Vec<&OutputElement<RecordingRenderer>> = drawn(&elements);
        if !asks {
            break drawn
                .iter()
                .map(|e| (matches!(e, OutputElement::Surface(_)), e.kind()))
                .collect::<Vec<_>>();
        }
        let [OutputElement::Plane(plane)] = drawn.as_slice() else {
            panic!("frame {frames}: the window on a plane: {drawn:?}");
        };
        let effect = plane.effect();
        let alpha = effect.tint[3];
        assert!(alpha > 0.0 && alpha < 1.0, "frame {frames}: {effect:?}");
        assert_eq!(effect.tint, [alpha; 4]);
        let center = effect
            .transform
            .map(koke_geom::Point::new(middle.0, middle.1))
            .expect("an affine map");
        assert!(
            (center.x() - middle.0).abs() < 1e-6 && (center.y() - middle.1).abs() < 1e-6,
            "frame {frames}: scaled about the middle: {center:?}"
        );
        assert!(frames < 40, "it ends after 400 ms");
    };
    assert_eq!(last, [(true, Kind::Unspecified)], "its plain surface");
    assert!((24..=26).contains(&frames), "400 ms at 16 ms: {frames}");
}

/// m4-plan E1 (Wayfire's `zoom_enabled_for = type equals "unmanaged"` at 0 ms): what is no
/// window of the window manager (a popup, the analogue of an X11 override-redirect window)
/// shows at once, whatever the configuration animates.
#[test]
fn a_popup_shows_at_once() {
    let mut fixture = Fixture::new().expect("a fixture");
    let output = fixture.output_id();
    draw(&mut fixture, output, now());
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    fixture.state_mut().animate_as_configured();

    map_menu(&mut fixture, &mut client, toplevel);
    let (_, elements) = elements(
        &mut fixture,
        output,
        after(now(), REFRESH),
        &mut OverlayCache::new(),
    );

    let drawn = drawn(&elements);
    let [OutputElement::Surface(menu), OutputElement::Surface(window)] = drawn.as_slice() else {
        panic!("the menu and its window as they are: {drawn:?}");
    };
    assert_eq!((menu.alpha(), window.alpha()), (1.0, 1.0));
}

fn map_menu(
    fixture: &mut Fixture,
    client: &mut TestClient,
    toplevel: crate::testkit::client::ClientToplevel,
) {
    let spec = PopupSpec::at((10, 10), (30, 20));
    let popup = client
        .create_popup(PopupParent::Toplevel(toplevel), spec)
        .expect("a popup");
    client.commit_popup(popup).expect("the initial commit");
    fixture.roundtrip(client).expect("a roundtrip");
    client
        .ack_popup_and_attach(
            popup,
            ShmContents::SizedPattern {
                width: 30,
                height: 20,
            },
        )
        .expect("mapped");
    fixture.roundtrip(client).expect("a roundtrip");
}

/// The meshes among `elements` (bent windows' surfaces and layers), front to back.
fn meshes(
    elements: &[OutputElement<RecordingRenderer>],
) -> Vec<&crate::elements::scene::WindowMesh<RecordingRenderer>> {
    elements
        .iter()
        .filter_map(|e| match e {
            OutputElement::Mesh(mesh) => Some(mesh),
            _ => None,
        })
        .collect()
}

/// Mod (Super) and the left button press at `from` start a move; the pointer goes through
/// `path` with the button held.
fn drag(fixture: &mut Fixture, from: (f64, f64), path: &[(f64, f64)]) {
    use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTMETA};
    fixture.key(KEY_LEFTMETA, true);
    fixture.pointer_at(from.0, from.1);
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_LEFTMETA, false);
    for &(x, y) in path {
        fixture.pointer_at(x, y);
    }
}

/// m4-plan E5: a window the user drags wobbles on a mesh (the default package's Wobbly on
/// the configuration's defaults: Wayfire's friction 3, spring_k 8), drawn as a mesh element whose geometry holds the mesh; let go, it is drawn frame after
/// frame without a commit of its client until it rests where it was dropped, then it is its
/// plain surface again, a candidate for scanout, and asks for no frame.
#[test]
fn a_dragged_window_wobbles_until_it_rests_as_its_plain_surface_without_a_commit() {
    use crate::elements::effect::MeshShape;
    use crate::testkit::input_codes::BTN_LEFT;
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let id = windows(&fixture)[0];
    let output = fixture.output_id();
    let rest = Rect::new(
        Point::new(100.0, 100.0),
        koke_geom::Size::new(64.0, 48.0).unwrap(),
    )
    .unwrap();
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rest)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let start = now();
    elements(&mut fixture, output, start, &mut OverlayCache::new());

    // The default package's Wobbly on the configuration's defaults (Wayfire's springs; its
    // transitions at once here).
    fixture.state_mut().animate_as_configured();
    fixture.state_mut().hold_the_default_wobbly();
    fixture
        .state_mut()
        .set_transition_defaults(TransitionDefaults::AT_ONCE);
    let path: Vec<(f64, f64)> = (1..=8)
        .map(|i| (110.0 + 40.0 * f64::from(i), 110.0))
        .collect();
    drag(&mut fixture, (110.0, 110.0), &path);
    let held = after(start, REFRESH);
    let (scene, drawn) = elements(&mut fixture, output, held, &mut OverlayCache::new());
    let visual = scene.windows[0].visual.as_ref().expect("it wobbles");
    let mesh = visual.mesh.expect("a mesh");
    let [bent] = meshes(&drawn)[..] else {
        panic!("one bent surface: {drawn:?}");
    };
    let MeshShape::Bezier(points) = bent.effect().shape else {
        panic!("a patch: {:?}", bent.effect());
    };
    // The output is at scale 1 at the origin: the patch is the mesh, in physical pixels.
    for (p, q) in points.iter().zip(mesh.points()) {
        assert!(
            (p.x() - q.x()).abs() < 1.0 && (p.y() - q.y()).abs() < 1.0,
            "{p:?} {q:?}"
        );
    }
    let reach = bent.geometry(smithay::utils::Scale::from(1.0));
    let bounds = mesh.bounds();
    assert!(
        f64::from(reach.loc.x) <= bounds.left()
            && f64::from(reach.loc.y) <= bounds.top()
            && f64::from(reach.loc.x + reach.size.w) >= bounds.right()
            && f64::from(reach.loc.y + reach.size.h) >= bounds.bottom(),
        "the element's geometry {reach:?} holds the mesh {bounds:?}"
    );

    fixture.button(BTN_LEFT, false);
    let dropped = fixture.state().windows().rect(id).expect("its rectangle");
    let mut target = held;
    let mut frames = 0;
    loop {
        target = after(target, REFRESH);
        let (_, asks) = draw(&mut fixture, output, target);
        frames += 1;
        if !asks {
            break;
        }
        assert!(frames < 3000 / 16 + 2, "it rests within 3 s of the release");
    }
    assert!(
        frames > 10,
        "it wobbled on after the release: {frames} frames"
    );
    let (scene, drawn) = elements(
        &mut fixture,
        output,
        after(target, REFRESH),
        &mut OverlayCache::new(),
    );
    assert!(
        scene.windows[0].visual.is_none(),
        "{:?}",
        scene.windows[0].visual
    );
    assert!(meshes(&drawn).is_empty());
    let [OutputElement::Surface(surface)] = self::drawn(&drawn)[..] else {
        panic!("one plain surface: {drawn:?}");
    };
    // Plain: a scanout candidate only where the plane policy offers it (m5a-tables 1.3).
    assert_eq!(surface.kind(), Kind::Unspecified);
    assert_eq!(
        fixture.state().windows().rect(id),
        Some(dropped),
        "where it was dropped"
    );
}

/// m4-plan E5: a window whose mesh reaches another output is drawn there too, and the two
/// outputs (1.5 and 1) draw the same mesh whichever draws first.
#[test]
fn a_wobbly_window_draws_the_same_mesh_on_two_outputs_in_either_order() {
    use crate::elements::effect::MeshShape;
    // Every run's changes and frames at the same times (the wobbly grid is the clock's).
    let start = after(now(), Duration::from_secs(100));
    let run = |left_first: bool| {
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        fixture.map_toplevel(&mut client).expect("a toplevel");
        let id = windows(&fixture)[0];
        let rest = Rect::new(
            Point::new(1240.0, 100.0),
            koke_geom::Size::new(64.0, 48.0).unwrap(),
        )
        .unwrap();
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, rest)));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let fx = fixture.state_mut().fx_mut();
        fx.grab(
            id,
            &crate::fx::SimulationChoice::BuiltIn(koke_anim::WobblyParams::WAYFIRE),
            rest,
            Scale120::from_wire(180).unwrap(),
            Point::new(1250.0, 110.0),
            start,
        );
        let moved = Rect::new(Point::new(1300.0, 160.0), rest.size()).unwrap();
        fx.drag_to(
            id,
            moved,
            Scale120::from_wire(180).unwrap(),
            after(start, Duration::from_millis(20)),
        );
        fx.release(id, after(start, Duration::from_millis(21)));
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, moved)));
        let outputs = fixture.output_ids();
        let order = if left_first {
            [outputs[0], outputs[1]]
        } else {
            [outputs[1], outputs[0]]
        };
        let (left, right) = (
            after(start, Duration::from_millis(40)),
            after(start, Duration::from_millis(45)),
        );
        let mut drawn = Vec::new();
        for output in order {
            let target = if output == outputs[0] { left } else { right };
            let (_, elements) = elements(&mut fixture, output, target, &mut OverlayCache::new());
            let shapes: Vec<MeshShape> =
                meshes(&elements).iter().map(|m| m.effect().shape).collect();
            drawn.push((output, shapes));
        }
        drawn.sort_by_key(|(output, _)| *output);
        drawn
    };
    let left_first = run(true);
    let right_first = run(false);
    assert_eq!(left_first, right_first);
    assert!(
        left_first.iter().all(|(_, shapes)| shapes.len() == 1),
        "{left_first:?}"
    );
}

/// m4-plan E3: a window its client minimizes squeezes into the middle of its output's bottom
/// edge (Wayfire's squeezimize, 500 ms sigmoid), drawn on a mesh frame after frame until its
/// end, and then not at all.
#[test]
fn a_client_minimize_squeezes_the_window_into_the_bottom_middle_of_its_output() {
    use crate::elements::effect::MeshShape;
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    fixture
        .state_mut()
        .set_transition_defaults(TransitionDefaults::wayfire());
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let id = windows(&fixture)[0];
    let output = fixture.output_id();
    let frame = fixture.state().output_frame(output).expect("a frame");
    let start = now();
    // The opening's zoom ends.
    draw(
        &mut fixture,
        output,
        after(start, Duration::from_millis(500)),
    );

    client.set_minimized(toplevel).expect("minimized");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        fixture.state().windows().shown_at(id).is_none(),
        "hidden at once"
    );
    let minimized = now().max(after(start, Duration::from_millis(500)));
    let halfway = after(minimized, Duration::from_millis(250));
    let (scene, drawn) = elements(&mut fixture, output, halfway, &mut OverlayCache::new());
    let squeeze = scene.windows[0]
        .visual
        .as_ref()
        .and_then(|v| v.squeeze)
        .expect("squeezing");
    assert!((squeeze.t - 0.5).abs() < 0.1, "{squeeze:?}");
    let [bent] = meshes(&drawn)[..] else {
        panic!("one bent surface: {drawn:?}");
    };
    let MeshShape::Squeeze { to, t, .. } = bent.effect().shape else {
        panic!("a squeeze: {:?}", bent.effect());
    };
    assert_eq!(t, squeeze.t);
    let size = frame.physical_size();
    assert_eq!(
        (to.left(), to.top(), to.width(), to.height()),
        (f64::from(size.w()) / 2.0, f64::from(size.h()), 0.0, 0.0),
        "into the middle of the bottom edge"
    );
    let mut target = halfway;
    let mut asks = true;
    while asks {
        target = after(target, REFRESH);
        asks = draw(&mut fixture, output, target).1;
        assert!(target < after(minimized, Duration::from_millis(600)));
    }
    let (scene, _) = elements(
        &mut fixture,
        output,
        after(target, REFRESH),
        &mut OverlayCache::new(),
    );
    assert!(
        scene.windows.is_empty(),
        "gone at its end: {:?}",
        scene.windows
    );
}

/// m4-plan E5: a bent window of several surfaces is one mesh of its raw layer when the scene
/// carries the layer (as the runtime attaches it at the output's scale), its part of the mesh
/// the layer's place on the frame; the element is drawn again when the layer's revision
/// changes, and only then; without the layer each surface is bent on its own part.
#[test]
fn a_bent_window_of_several_surfaces_samples_its_layer_and_follows_its_revision() {
    use crate::elements::effect::MeshPart;
    use crate::elements::scene::SceneWindowLayer;
    use smithay::backend::allocator::Fourcc;
    use smithay::backend::renderer::ImportMem as _;
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let sub = client
        .create_subsurface(toplevel, (8, 8))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(
            sub,
            ShmContents::White {
                width: 16,
                height: 16,
            },
        )
        .expect("its buffer");
    client.commit(toplevel).expect("the parent's commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = windows(&fixture)[0];
    let output = fixture.output_id();
    let start = now();
    let rest = fixture.state().windows().rect(id).expect("its rectangle");
    let fx = fixture.state_mut().fx_mut();
    fx.grab(
        id,
        &crate::fx::SimulationChoice::BuiltIn(koke_anim::WobblyParams::WAYFIRE),
        rest,
        Scale120::ONE,
        rest.origin(),
        start,
    );
    let moved = Rect::new(Point::new(rest.left() + 50.0, rest.top()), rest.size()).unwrap();
    fx.drag_to(
        id,
        moved,
        Scale120::ONE,
        after(start, Duration::from_millis(5)),
    );
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, moved)));
    let target = after(start, Duration::from_millis(10));
    let frame = fixture.state().output_frame(output).expect("a frame");

    let (_, alone) = elements(&mut fixture, output, target, &mut OverlayCache::new());
    assert_eq!(
        meshes(&alone).len(),
        2,
        "each surface on its own part: {alone:?}"
    );

    let mut renderer = RecordingRenderer::new();
    let texture = renderer
        .import_memory(
            &[255; 4 * 80 * 60],
            Fourcc::Argb8888,
            (80, 60).into(),
            false,
        )
        .expect("a texture");
    let layer = |revision| SceneWindowLayer {
        id: Id::new(),
        texture: std::rc::Rc::new(texture.clone()),
        rect: Rectangle::new((-4, -4).into(), (80, 60).into()),
        scale: Scale120::ONE,
        revision,
    };
    let first = layer(1);
    let mut commits = Vec::new();
    for revision in [1, 1, 2] {
        let mut scene = fixture.state_mut().scene_at(output, target);
        scene.windows[0].layer = Some(SceneWindowLayer {
            revision,
            ..first.clone()
        });
        let placed = output_elements(&mut renderer, &scene, &frame, &mut OverlayCache::new())
            .expect("the elements");
        let [bent] = meshes(&placed.elements)[..] else {
            panic!("one mesh of the layer: {:?}", placed.elements);
        };
        let effect = bent.effect();
        // The layer reaches 4 pixels up and left of the frame's corner, and past its other
        // sides.
        let MeshPart { u, v } = effect.part;
        assert!(
            u[0] < 0.0 && v[0] < 0.0 && u[1] > 1.0 && v[1] > 1.0,
            "{effect:?}"
        );
        commits.push(bent.current_commit());
    }
    assert_eq!(
        commits[0], commits[1],
        "the same revision draws nothing new"
    );
    assert_ne!(commits[1], commits[2], "a new revision is drawn again");
}

/// m4-plan E5: a window let go that still wobbles springs into the place the window manager
/// gives it next (a snap's, a maximize's, the policy's), and rests there as it is.
#[test]
fn a_wobbling_window_placed_elsewhere_wobbles_into_its_new_place() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let id = windows(&fixture)[0];
    let output = fixture.output_id();
    let rest = fixture.state().windows().rect(id).expect("its rectangle");
    let start = now();
    let fx = fixture.state_mut().fx_mut();
    fx.grab(
        id,
        &crate::fx::SimulationChoice::BuiltIn(koke_anim::WobblyParams::WAYFIRE),
        rest,
        Scale120::ONE,
        rest.origin(),
        start,
    );
    let moved = Rect::new(Point::new(rest.left() + 80.0, rest.top()), rest.size()).unwrap();
    fx.drag_to(
        id,
        moved,
        Scale120::ONE,
        after(start, Duration::from_millis(10)),
    );
    fx.release(id, after(start, Duration::from_millis(11)));
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, moved)));
    draw(&mut fixture, output, after(start, REFRESH));

    let snapped = Rect::new(Point::new(300.0, 200.0), rest.size()).unwrap();
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, snapped)));
    let mut target = after(start, REFRESH);
    let mut frames = 0;
    let rested = loop {
        target = after(target, REFRESH);
        let (scene, asks) = draw(&mut fixture, output, target);
        frames += 1;
        if frames == 20 {
            // A third of a second on, the mesh is on its way to the new place.
            let bounds = fixture
                .state_mut()
                .fx_mut()
                .mesh_bounds(id, snapped, target)
                .expect("it wobbles");
            assert!(
                bounds.intersects(&snapped),
                "{bounds:?} towards {snapped:?}"
            );
            assert!(!bounds.intersects(&moved), "{bounds:?} left {moved:?}");
        }
        if !asks {
            break scene;
        }
        assert!(target < after(start, Duration::from_secs(4)), "it rests");
    };
    assert!(frames > 20, "{frames}");
    assert!(
        rested.windows[0].visual.is_none(),
        "{:?}",
        rested.windows[0].visual
    );
    assert_eq!(fixture.state().windows().rect(id), Some(snapped));
}

/// m4-plan E5: a window kokeWM decorates wobbles as its whole frame: the mesh spans the frame
/// with the decoration, the client's surface its part inside it (below the title bar, inside
/// the border).
#[test]
fn a_decorated_window_wobbles_as_its_frame() {
    use crate::testkit::client::DecorationMode;
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: 64,
                height: 48,
            },
        )
        .expect("mapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = windows(&fixture)[0];
    let output = fixture.output_id();
    let rest = fixture.state().windows().rect(id).expect("its frame");
    let start = now();
    let fx = fixture.state_mut().fx_mut();
    fx.grab(
        id,
        &crate::fx::SimulationChoice::BuiltIn(koke_anim::WobblyParams::WAYFIRE),
        rest,
        Scale120::ONE,
        rest.origin(),
        start,
    );
    let moved = Rect::new(
        Point::new(rest.left() + 60.0, rest.top() + 30.0),
        rest.size(),
    )
    .unwrap();
    fx.drag_to(
        id,
        moved,
        Scale120::ONE,
        after(start, Duration::from_millis(5)),
    );
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, moved)));
    let (_, drawn) = elements(
        &mut fixture,
        output,
        after(start, Duration::from_millis(10)),
        &mut OverlayCache::new(),
    );
    let [bent] = meshes(&drawn)[..] else {
        panic!("one bent surface: {drawn:?}");
    };
    let part = bent.effect().part;
    let (w, h) = (rest.width(), rest.height());
    let expect = |got: f64, want: f64| assert!((got - want).abs() < 1e-9, "{part:?}");
    // Wayfire's decoration: a border of 3 and a title bar of 25 above the border.
    expect(part.u[0], 3.0 / w);
    expect(part.u[1], (3.0 + 64.0) / w);
    expect(part.v[0], 28.0 / h);
    expect(part.v[1], (28.0 + 48.0) / h);
}

/// Where the four corners of `mesh`'s surface are drawn (its parameters' (0, 0), (1, 0),
/// (0, 1), (1, 1)), in the output's physical pixels.
fn mesh_corners(mesh: &crate::elements::scene::WindowMesh<RecordingRenderer>) -> [(f64, f64); 4] {
    let surface = mesh.effect().surface();
    [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(u, v)| {
        let p = surface.point(u, v);
        (p.x(), p.y())
    })
}

/// `points` turned by `radians` about `middle` (clockwise on the screen, as wrot turns).
fn turned(points: [(f64, f64); 4], radians: f64, middle: (f64, f64)) -> [(f64, f64); 4] {
    use koke_geom::{Affine2, OutputPhysical};
    let map = Affine2::<OutputPhysical>::rotation(radians).about(Point::new(middle.0, middle.1));
    points.map(|(x, y)| {
        let p = map.map(Point::new(x, y));
        (p.x(), p.y())
    })
}

fn assert_near(got: [(f64, f64); 4], want: [(f64, f64); 4], what: &str) {
    assert_within(got, want, 1e-6, what);
}

fn assert_within(got: [(f64, f64); 4], want: [(f64, f64); 4], tolerance: f64, what: &str) {
    for (g, w) in got.iter().zip(&want) {
        assert!(
            (g.0 - w.0).abs() < tolerance && (g.1 - w.1).abs() < tolerance,
            "{what}: {got:?} != {want:?}"
        );
    }
}

/// The one bent surface of output `output`'s frame for `target`, its corners, and the
/// window's look in the scene.
fn bent_corners(
    fixture: &mut Fixture,
    output: OutputId,
    target: MonoTime,
) -> ([(f64, f64); 4], crate::fx::VisualState) {
    let (scene, drawn) = elements(fixture, output, target, &mut OverlayCache::new());
    let [bent] = meshes(&drawn)[..] else {
        panic!("one bent surface: {drawn:?}");
    };
    let visual = scene.windows[0].visual.clone().expect("drawn by fx");
    (mesh_corners(bent), visual)
}

/// CP-M4-4 R1-1 (m4-plan E5, E16; J-1207): a window wrot turned wobbles turned as the user
/// drags it: its mesh is the mesh of the same moment straight, turned about the middle of
/// its frame.
#[test]
fn a_turned_window_wobbles_turned() {
    use std::f64::consts::FRAC_PI_4;
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let id = windows(&fixture)[0];
    let output = fixture.output_id();
    let rest = Rect::new(
        Point::new(100.0, 100.0),
        koke_geom::Size::new(64.0, 48.0).unwrap(),
    )
    .unwrap();
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rest)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let start = now();
    elements(&mut fixture, output, start, &mut OverlayCache::new());
    fixture.state_mut().fx_mut().set_rotation(id, FRAC_PI_4);
    fixture.state_mut().animate_as_configured();
    fixture.state_mut().hold_the_default_wobbly();
    fixture
        .state_mut()
        .set_transition_defaults(TransitionDefaults::AT_ONCE);
    let path: Vec<(f64, f64)> = (1..=8)
        .map(|i| (110.0 + 40.0 * f64::from(i), 110.0))
        .collect();
    drag(&mut fixture, (110.0, 110.0), &path);
    let held = after(start, REFRESH);

    let (corners, visual) = bent_corners(&mut fixture, output, held);
    assert!(visual.mesh.is_some(), "it wobbles: {visual:?}");
    assert_eq!(visual.rotation, FRAC_PI_4);
    fixture.state_mut().fx_mut().set_rotation(id, 0.0);
    let (straight, _) = bent_corners(&mut fixture, output, held);
    // The output is at scale 1 at the origin: its physical pixels are the logical ones.
    let r = visual.drawn;
    let middle = (r.left() + r.width() / 2.0, r.top() + r.height() / 2.0);
    assert_near(corners, turned(straight, FRAC_PI_4, middle), "turned");
}

/// CP-M4-4 R1-1 (m4-plan E5, E16): the decoration of a turned window kokeWM decorates (its
/// emergency frame since m6-plan U6) turns with it while it wobbles: each part where the same
/// part of the straight window is, turned about the middle of the frame.
#[test]
fn a_turned_decorated_window_wobbles_with_its_decoration_turned() {
    use crate::elements::effect::SdfShape;
    use crate::testkit::client::DecorationMode;
    use std::f64::consts::FRAC_PI_4;
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: 64,
                height: 48,
            },
        )
        .expect("mapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = windows(&fixture)[0];
    let output = fixture.output_id();
    let rest = fixture.state().windows().rect(id).expect("its frame");
    let start = now();
    let fx = fixture.state_mut().fx_mut();
    fx.grab(
        id,
        &crate::fx::SimulationChoice::BuiltIn(koke_anim::WobblyParams::WAYFIRE),
        rest,
        Scale120::ONE,
        rest.origin(),
        start,
    );
    let moved = Rect::new(
        Point::new(rest.left() + 60.0, rest.top() + 30.0),
        rest.size(),
    )
    .unwrap();
    fx.drag_to(
        id,
        moved,
        Scale120::ONE,
        after(start, Duration::from_millis(5)),
    );
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, moved)));
    let target = after(start, Duration::from_millis(10));
    // Where each part of the decoration (its emergency frame, m6-plan U6) is drawn: the
    // corners of its area, placed; its pieces made as the runtime makes them, of the
    // recording renderer's textures.
    let parts = |fixture: &mut Fixture| -> Vec<[(f64, f64); 4]> {
        use crate::app::policy::images::{ImageBudget, ImageStore};
        use crate::app::ui::paint::decorations::{UiPaint, UiShows};
        use crate::app::ui::paint::frames::{AtRest, attach};
        use crate::app::ui::paint::testing::RecordingStore;
        use crate::elements::ui::UiElement;
        let mut scene = fixture.state_mut().scene_at(output, target);
        let out = fixture.state().output_frame(output).expect("a frame");
        let census = koke_resource::census::Census::default();
        let mut paint = UiPaint::new(&census, crate::app::ui::text_cache::testing::library());
        let revision = fixture
            .state()
            .decoration_revision(id)
            .expect("the emergency frame")
            .clone();
        paint.published(id, Some(UiShows::Emergency(revision)));
        let mut images = ImageStore::new(&census, ImageBudget::PLAN);
        let store = RecordingStore::default();
        attach(
            &mut paint,
            &mut images,
            &store,
            output,
            &out,
            &mut scene,
            &AtRest,
            None,
        );
        let drawn = output_elements(
            &mut RecordingRenderer::new(),
            &scene,
            &out,
            &mut OverlayCache::new(),
        )
        .expect("the elements")
        .elements;
        drawn
            .iter()
            .filter_map(|e| match e {
                OutputElement::Ui(UiElement::Shape(shape) | UiElement::Opaque(shape, _)) => {
                    Some(shape)
                }
                _ => None,
            })
            .filter_map(|shape| {
                let area = match *shape.shape() {
                    SdfShape::Fill { area, .. }
                    | SdfShape::Border { area, .. }
                    | SdfShape::Shadow { area, .. } => area.rect,
                    SdfShape::Segment { .. } => return None,
                };
                let map = shape.place().map;
                Some(
                    [
                        (area.left(), area.top()),
                        (area.right(), area.top()),
                        (area.left(), area.bottom()),
                        (area.right(), area.bottom()),
                    ]
                    .map(|(x, y)| {
                        let p = map.map(Point::new(x, y)).expect("affine");
                        (p.x(), p.y())
                    }),
                )
            })
            .collect()
    };
    let straight = parts(&mut fixture);
    assert!(!straight.is_empty(), "a decoration");
    fixture.state_mut().fx_mut().set_rotation(id, FRAC_PI_4);
    let (_, visual) = bent_corners(&mut fixture, output, target);
    assert!(visual.mesh.is_some(), "it wobbles: {visual:?}");
    let turned_parts = parts(&mut fixture);
    assert_eq!(turned_parts.len(), straight.len());
    let r = visual.drawn;
    let middle = (r.left() + r.width() / 2.0, r.top() + r.height() / 2.0);
    for (got, want) in turned_parts.into_iter().zip(straight) {
        assert_near(got, turned(want, FRAC_PI_4, middle), "a part turned");
    }
}

/// CP-M4-4 R1-1 (m4-plan E5, E8): a window let go that still wobbles slides with its group
/// when the output switches it at once: its mesh is drawn moved by the slide, and the
/// bounds that choose the outputs it is drawn on are moved with it.
#[test]
fn a_wobbling_window_slides_with_its_group() {
    use crate::fx::GroupSwitch;
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let id = windows(&fixture)[0];
    let output = fixture.output_id();
    let rest = fixture.state().windows().rect(id).expect("its rectangle");
    let size = fixture
        .state()
        .output_frame(output)
        .expect("a frame")
        .logical_rect()
        .to_f64()
        .size();
    let start = now();
    let fx = fixture.state_mut().fx_mut();
    fx.grab(
        id,
        &crate::fx::SimulationChoice::BuiltIn(koke_anim::WobblyParams::WAYFIRE),
        rest,
        Scale120::ONE,
        rest.origin(),
        start,
    );
    let moved = Rect::new(Point::new(rest.left() + 80.0, rest.top()), rest.size()).unwrap();
    fx.drag_to(
        id,
        moved,
        Scale120::ONE,
        after(start, Duration::from_millis(10)),
    );
    fx.release(id, after(start, Duration::from_millis(11)));
    let switch = GroupSwitch {
        output,
        cells: (1, 0),
        size,
        hidden: vec![id],
        shown: Vec::new(),
        stays: Vec::new(),
    };
    let spec = TransitionSpec {
        effect: EffectKind::Slide,
        duration: Duration::from_millis(300),
        curve: Curve::wf_linear(),
        params: None,
    };
    fx.slide(switch, &spec, after(start, Duration::from_millis(12)));
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, moved)));
    let target = after(start, Duration::from_millis(100));

    let (corners, visual) = bent_corners(&mut fixture, output, target);
    let mesh = visual.mesh.as_ref().expect("it wobbles");
    let (dx, dy) = (
        visual.drawn.left() - visual.rest.left(),
        visual.drawn.top() - visual.rest.top(),
    );
    assert!(dx < -100.0 && dy == 0.0, "sliding out: {visual:?}");
    // The output is at scale 1 at the origin; the window is not decorated: the mesh at rest
    // is its frame, in physical pixels.
    let points = mesh.points();
    let at_rest = [points[0], points[3], points[12], points[15]].map(|p| (p.x(), p.y()));
    assert_near(corners, at_rest.map(|(x, y)| (x + dx, y + dy)), "slid");
    // The bounds an output picks the window by are not slid: the slide is the output's view
    // of its group, drawn on that output alone (J-1222's revisit).
    let bounds = fixture
        .state_mut()
        .fx_mut()
        .mesh_bounds(id, visual.rest, target)
        .expect("it wobbles");
    assert_eq!(bounds, mesh.bounds(), "not slid");
}

/// J-1222 (CP-M4-4 R1's review): an output picks the windows it draws by where they are
/// drawn, not where they rest: a window wrot turned so that a corner reaches the next
/// output is drawn there too, turned (its rest does not reach it).
#[test]
fn a_turned_window_is_drawn_on_the_output_its_turned_frame_reaches() {
    use std::f64::consts::FRAC_PI_4;
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let id = windows(&fixture)[0];
    let rest = Rect::new(
        Point::new(1215.0, 100.0),
        koke_geom::Size::new(64.0, 48.0).unwrap(),
    )
    .unwrap();
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rest)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let right = fixture.output_ids()[1];
    let target = now();
    assert!(
        fixture
            .state_mut()
            .scene_at(right, target)
            .windows
            .is_empty(),
        "straight, it rests on the left output alone"
    );
    fixture.state_mut().fx_mut().set_rotation(id, FRAC_PI_4);
    let turned = fixture.state_mut().scene_at(right, target);
    let [window] = &turned.windows[..] else {
        panic!(
            "the turned window on the right output: {:?}",
            turned.windows
        );
    };
    assert_eq!(window.visual.as_ref().expect("turned").rotation, FRAC_PI_4);
}

/// J-1222's revisit: a window that wobbles as its group slides out of its output is not
/// drawn on the next output the slide takes it towards (as a window that does not wobble is
/// not): the slide is its own output's.
#[test]
fn a_wobbling_window_sliding_off_its_output_is_not_drawn_on_the_next() {
    use crate::fx::GroupSwitch;
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let id = windows(&fixture)[0];
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let rest = Rect::new(
        Point::new(1100.0, 100.0),
        koke_geom::Size::new(64.0, 48.0).unwrap(),
    )
    .unwrap();
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rest)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let size = fixture
        .state()
        .output_frame(left)
        .expect("a frame")
        .logical_rect()
        .to_f64()
        .size();
    let start = now();
    let fx = fixture.state_mut().fx_mut();
    fx.grab(
        id,
        &crate::fx::SimulationChoice::BuiltIn(koke_anim::WobblyParams::WAYFIRE),
        rest,
        Scale120::ONE,
        rest.origin(),
        start,
    );
    let moved = Rect::new(Point::new(rest.left() + 10.0, rest.top()), rest.size()).unwrap();
    fx.drag_to(
        id,
        moved,
        Scale120::ONE,
        after(start, Duration::from_millis(10)),
    );
    fx.release(id, after(start, Duration::from_millis(11)));
    let switch = GroupSwitch {
        output: left,
        cells: (-1, 0),
        size,
        hidden: vec![id],
        shown: Vec::new(),
        stays: Vec::new(),
    };
    let spec = TransitionSpec {
        effect: EffectKind::Slide,
        duration: Duration::from_millis(300),
        curve: Curve::wf_linear(),
        params: None,
    };
    fx.slide(switch, &spec, after(start, Duration::from_millis(12)));
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, moved)));
    let target = after(start, Duration::from_millis(100));
    let on_left = fixture.state_mut().scene_at(left, target);
    let visual = on_left.windows[0].visual.clone().expect("drawn by fx");
    assert!(visual.mesh.is_some(), "it wobbles: {visual:?}");
    assert!(
        visual.drawn.left() > 1280.0,
        "slid past the edge: {visual:?}"
    );
    assert!(
        fixture
            .state_mut()
            .scene_at(right, target)
            .windows
            .is_empty(),
        "the slide shows on its own output"
    );
}

/// CP-M4-4 R1-1 (m4-plan E3, E16): a window wrot turned squeezes turned when it is
/// minimized: its squeeze starts from the turned frame (the turn does not jump away), is drawn
/// under the turn about the middle of its frame, and still goes into the middle of its
/// output's bottom edge.
#[test]
fn a_turned_window_squeezes_turned() {
    use koke_render::ops::MeshSurface;
    use std::f64::consts::FRAC_PI_4;
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    fixture
        .state_mut()
        .set_transition_defaults(TransitionDefaults::wayfire());
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let id = windows(&fixture)[0];
    let output = fixture.output_id();
    let size = fixture
        .state()
        .output_frame(output)
        .expect("a frame")
        .physical_size();
    let start = now();
    draw(
        &mut fixture,
        output,
        after(start, Duration::from_millis(500)),
    );
    fixture.state_mut().fx_mut().set_rotation(id, FRAC_PI_4);

    client.set_minimized(toplevel).expect("minimized");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let minimized = now().max(after(start, Duration::from_millis(500)));
    // The output is at scale 1 at the origin; the window is not decorated: its frame at rest
    // is its rectangle, in physical pixels.
    let (begun, visual) = bent_corners(
        &mut fixture,
        output,
        after(minimized, Duration::from_millis(1)),
    );
    assert!(visual.squeeze.is_some_and(|s| s.t > 0.0), "{visual:?}");
    let r = visual.rest;
    let middle = (r.left() + r.width() / 2.0, r.top() + r.height() / 2.0);
    let frame = [
        (r.left(), r.top()),
        (r.right(), r.top()),
        (r.left(), r.bottom()),
        (r.right(), r.bottom()),
    ];
    assert_within(
        begun,
        turned(frame, FRAC_PI_4, middle),
        1.0,
        "from the turned frame",
    );

    let quarter = after(minimized, Duration::from_millis(125));
    let (_, drawn) = elements(&mut fixture, output, quarter, &mut OverlayCache::new());
    let [bent] = meshes(&drawn)[..] else {
        panic!("one bent surface: {drawn:?}");
    };
    let MeshSurface::Squeeze {
        from, to, onto, t, ..
    } = bent.effect().surface()
    else {
        panic!("a squeeze: {:?}", bent.effect());
    };
    assert!(t > 0.0 && t < 1.0, "{t}");
    assert_eq!(
        (from.left(), from.top(), from.right(), from.bottom()),
        (r.left(), r.top(), r.right(), r.bottom()),
        "the frame squeezes as it lies"
    );
    let placed = |x: f64, y: f64| {
        let p = onto.map(Point::new(x, y));
        (p.x(), p.y())
    };
    assert_near(
        frame.map(|(x, y)| placed(x, y)),
        turned(frame, FRAC_PI_4, middle),
        "drawn turned",
    );
    let into = (f64::from(size.w()) / 2.0, f64::from(size.h()));
    for (x, y) in [(to.left(), to.top()), (to.right(), to.bottom())] {
        let (x, y) = placed(x, y);
        assert!(
            (x - into.0).abs() < 1e-6 && (y - into.1).abs() < 1e-6,
            "into {into:?}: ({x}, {y})"
        );
    }
}

/// The policy's rule of `trigger` for every window: `effect` over `ms`.
fn contract_rule(
    trigger: koke_policy::contract::AnimationTrigger,
    effect: koke_policy::contract::Effect,
    ms: u32,
) -> koke_policy::contract::AnimationRule {
    koke_policy::contract::AnimationRule {
        trigger,
        window_match: None,
        spec: koke_policy::contract::AnimationSpec {
            effect,
            duration_ms: ms,
            curve: None,
            params: None,
            user_effect: None,
        },
    }
}

/// Version 4's rules of trigger OPEN (m7-stage4-freeze 1.6): a window whose opening no command
/// animates (`ManageReply.open` absent) zooms by the rule though the configuration fades it;
/// the command's own transition comes first.
#[test]
fn the_rules_of_open_animate_an_opening_no_command_animates() {
    use koke_policy::contract::{AnimationTrigger, Effect as Built};
    for (commanded, looks) in [(None, "zoom"), (Some(AppChoice::AtOnce), "at once")] {
        let mut fixture = Fixture::new().expect("a fixture");
        let state = fixture.state_mut();
        state.set_transition_defaults(fading(400));
        state.declare_animation_rules(vec![contract_rule(
            AnimationTrigger::Open,
            Built::Zoom,
            400,
        )]);
        let output = fixture.output_id();
        let mut client = fixture.connect().expect("a client");
        let toplevel = client.create_toplevel().expect("a toplevel");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let [id] = windows(&fixture)[..] else {
            panic!("one window");
        };
        if let Some(choice) = commanded.clone() {
            fixture
                .state_mut()
                .apply_effect(Effect::Transition(TransitionTarget::Open(id), choice));
        }
        client
            .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
            .expect("mapped");
        fixture.roundtrip(&mut client).expect("a roundtrip");

        let scene = fixture.state_mut().scene_at(output, after(now(), REFRESH));
        let visual = scene.windows[0].visual.clone();
        match looks {
            "zoom" => assert!(
                visual
                    .as_ref()
                    .is_some_and(|v| v.drawn.width() < v.rest.width()),
                "{commanded:?}: {visual:?}"
            ),
            _ => assert!(visual.is_none(), "{commanded:?}: {visual:?}"),
        }
    }
}

/// Version 4's rules of trigger RESTORE (m7-stage4-freeze 1.6; J-6131): a restore no command
/// animates takes the RESTORE rule (here at once though the MINIMIZE rule fades); without
/// one, the MINIMIZE rule animates the restore as it did before version 4.
#[test]
fn the_rules_of_restore_come_before_those_of_minimize() {
    use koke_policy::contract::{AnimationTrigger, Effect as Built};
    let minimize = contract_rule(AnimationTrigger::Minimize, Built::Fade, 400);
    let restore = contract_rule(AnimationTrigger::Restore, Built::None, 400);
    for (rules, restored_at_once) in [
        (vec![restore, minimize.clone()], true),
        (vec![minimize.clone()], false),
    ] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        fixture.map_toplevel(&mut client).expect("a toplevel");
        let output = fixture.output_id();
        let [id] = windows(&fixture)[..] else {
            panic!("one window");
        };
        fixture.state_mut().declare_animation_rules(rules.clone());
        let state = fixture.state_mut();
        state.apply_effect(Effect::Wm(WmOp::SetMinimized(id, true)));
        let scene = state.scene_at(output, after(now(), REFRESH));
        assert!(
            scene.windows.first().is_some_and(|w| w.visual.is_some()),
            "the MINIMIZE rule fades the minimize: {rules:?}"
        );
        let state = fixture.state_mut();
        state.apply_effect(Effect::Wm(WmOp::SetMinimized(id, false)));
        let scene = state.scene_at(output, after(now(), REFRESH * 2));
        let visual = scene.windows.first().and_then(|w| w.visual.clone());
        assert_eq!(visual.is_none(), restored_at_once, "{rules:?}: {visual:?}");
    }
}

// judgment-log 146.7: a window whose crossfade brings it in from another output.

/// How long [`cross_fading_onto_the_left`]'s crossfade runs.
const WAY_IN: Duration = Duration::from_secs(1);

/// The two-output fixture (left 1.5, right 1; 1280x800 logical each) with one window far
/// right on the right output (at x 2000), made fullscreen on the left output by its client
/// with a crossfade of [`WAY_IN`], linear (fx's own seed, as `app::output`'s crossfade tests
/// have it: the renderer's snapshot of the old contents is not there), its client taking the
/// cover: the crossfade runs from where the window was on the right output, and the window
/// rests on the left one. The clock is pinned at the crossfade's start while the pin lives.
fn cross_fading_onto_the_left() -> (Fixture, TestClient, MonoTime, Pin) {
    let start = now();
    let pin = Pin::at(start);
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let [id] = windows(&fixture)[..] else {
        panic!("one window");
    };
    let size = fixture.state().windows().rect(id).expect("placed").size();
    let from = Rect::new(Point::new(2000.0, 100.0), size).expect("a rect");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, from)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .set_fullscreen_on(toplevel, "fixture-1")
        .expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state().windows().rect(id),
        Some(from),
        "its place waits for its client"
    );
    let spec = TransitionSpec {
        effect: EffectKind::Crossfade,
        duration: WAY_IN,
        curve: Curve::wf_linear(),
        params: None,
    };
    let seeded = fixture
        .state_mut()
        .fx_mut()
        .seed_crossfade(id, from, &spec, start);
    assert!(seeded.is_some(), "seeded");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let cover = Rect::new(
        Point::new(0.0, 0.0),
        koke_geom::Size::new(1280.0, 800.0).expect("a size"),
    )
    .expect("a rect");
    assert_eq!(
        fixture.state().windows().rect(id),
        Some(cover),
        "it rests on the left output's cover"
    );
    drop(fixture.state_mut().take_redraw());
    (fixture, client, start, pin)
}

/// Acknowledges the latest configure of `toplevel` and commits a buffer of its size.
fn take_configured_size(client: &mut TestClient, toplevel: ClientToplevel) {
    let (serial, configure) = *client.configures(toplevel).last().expect("a configure");
    let (width, height) = configure.size;
    client.ack_configure(toplevel, serial).expect("acked");
    client
        .attach_shm(toplevel, ShmContents::SizedPattern { width, height })
        .expect("committed");
}

/// The window of `scene`, if it draws one: whether fx draws it away from its rest (its
/// visual's frame is not where it rests).
fn drawn_away(scene: &SceneSnapshot, rest: Rect<f64, koke_geom::GlobalLogical>) -> Option<bool> {
    let window = scene.windows.first()?;
    Some(window.visual.as_ref().is_some_and(|v| v.drawn != rest))
}

/// RB-05 (judgment-log 146.7): the left output's frames of the crossfade's start do not draw
/// the window (its way is still on the right output), but the left output asks for its next
/// frames all the way, as the right one does drawing it: it draws the window as its way comes
/// in, and at rest at the end, after which neither output asks for a frame. Before, only the
/// output that drew the window in motion asked, and the left output showed nothing of the
/// window until something else asked it (a commit elsewhere did before P4).
#[test]
fn a_window_cross_fading_in_from_another_output_asks_the_output_it_rests_on() {
    let (mut fixture, _client, start, _pin) = cross_fading_onto_the_left();
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let rest = fixture.state().windows().world().windows[0].rect;
    let end = after(start, WAY_IN);
    // (k, the left's window drawn away from its rest, the left asks, the right's, asks)
    let mut frames = Vec::new();
    for k in 1..=70 {
        let target = after(start, REFRESH * k);
        let (on_left, left_asks) = draw(&mut fixture, left, target);
        let (on_right, right_asks) = draw(&mut fixture, right, target);
        frames.push((
            k,
            drawn_away(&on_left, rest),
            left_asks,
            drawn_away(&on_right, rest),
            right_asks,
        ));
        if target >= end {
            break;
        }
    }
    assert_eq!(
        frames[0],
        (1, None, true, Some(true), true),
        "the way starts on the right; both ask: {frames:?}"
    );
    let (before_end, last) = frames.split_at(frames.len() - 1);
    // The right asks to the end only because the way, from x 2000 into the 1280 wide cover,
    // meets it until the crossfade ends; a nearer start would end the right's asks sooner.
    assert!(
        before_end.iter().all(|f| f.2 && f.4),
        "both ask until the end: {frames:?}"
    );
    assert_eq!(
        last,
        [(last[0].0, Some(false), false, None, false)],
        "at the end the left draws it at rest and neither asks: {frames:?}"
    );
    let left_draws: Vec<Option<bool>> = frames.iter().map(|f| f.1).collect();
    let came_in = left_draws
        .iter()
        .position(Option::is_some)
        .expect("the left draws it");
    assert!(
        came_in > 1 && left_draws[came_in..].iter().all(Option::is_some),
        "the left draws it from when its way comes in: {frames:?}"
    );
    assert!(
        left_draws[came_in..left_draws.len() - 1]
            .iter()
            .all(|&away| away == Some(true)),
        "on its way: {frames:?}"
    );
}

/// RB-01 (judgment-log 146.7; W1's J-11262): the right output goes while the crossfade's way
/// is still on it (the crossfade goes on: the window does not rest on the right output, so
/// its going does not end it). The left output, asked by its frame of the start, draws on as
/// it asks until the window rests: its last frame draws the window at rest. Before, nothing
/// asked the left output once the right one went, and it never drew the window.
#[test]
fn a_window_cross_fading_in_from_an_output_that_goes_is_drawn_where_it_rests() {
    let (mut fixture, mut client, start, _pin) = cross_fading_onto_the_left();
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let rest = fixture.state().windows().world().windows[0].rect;
    let first = after(start, REFRESH);
    let (on_left, mut asks) = draw(&mut fixture, left, first);
    let (on_right, _) = draw(&mut fixture, right, first);
    assert_eq!(
        (drawn_away(&on_left, rest), drawn_away(&on_right, rest)),
        (None, Some(true)),
        "the way starts on the right"
    );

    fixture.remove_output(right);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state().fx.under_way().crossfades, 1, "it goes on");
    let removal = fixture.state_mut().take_redraw();
    asks |= removal.damage_of(left).is_some() || removal.animating.contains(&left);

    // The left output draws a frame each refresh while it is asked: (k, its window drawn
    // away from its rest).
    let mut frames = Vec::new();
    for k in 2..=70 {
        if !asks {
            break;
        }
        let target = after(start, REFRESH * k);
        let (scene, again) = draw(&mut fixture, left, target);
        frames.push((k, drawn_away(&scene, rest), target >= after(start, WAY_IN)));
        asks = again;
    }
    assert!(!asks, "it stops asking: {frames:?}");
    assert_eq!(
        frames.last().map(|&(_, drawn, ended)| (drawn, ended)),
        Some((Some(false), true)),
        "its last frame, at the end, draws the window at rest: {frames:?}"
    );
}

// RR-04 (judgment-log 146.8): the outputs that only wait for a window in motion are the ones
// it rests on, and only while fx draws it in motion.

/// The frames 1 to 3 (a refresh apart from `start`) of the left output and then the right:
/// for each, (the left's windows, whether it asks for its next frame, the right's, whether it
/// asks).
fn three_frames(fixture: &mut Fixture, start: MonoTime) -> Vec<(usize, bool, usize, bool)> {
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    (1..=3)
        .map(|k| {
            let target = after(start, REFRESH * k);
            let (on_left, left_asks) = draw(fixture, left, target);
            let (on_right, right_asks) = draw(fixture, right, target);
            (
                on_left.windows.len(),
                left_asks,
                on_right.windows.len(),
                right_asks,
            )
        })
        .collect()
}

/// A window wholly on the right output opens with a zoom: the right output draws it in
/// motion and asks for its next frames; the left one, which the window neither rests on nor
/// is drawn on, draws no window and asks for none.
#[test]
fn a_window_moving_on_one_output_asks_the_other_for_no_frame() {
    let start = now();
    let _pin = Pin::at(start);
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let [id] = windows(&fixture)[..] else {
        panic!("one window");
    };
    let size = fixture.state().windows().rect(id).expect("placed").size();
    let rest = Rect::new(Point::new(2000.0, 100.0), size).expect("a rect");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rest)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let right = fixture.output_ids()[1];
    assert_eq!(
        fixture
            .state()
            .outputs_drawing(id)
            .collect::<std::collections::BTreeSet<_>>(),
        std::collections::BTreeSet::from([right]),
        "it rests on the right output alone"
    );
    fixture.state_mut().fx_mut().show(id, &zoom(400), start);

    let frames = three_frames(&mut fixture, start);

    assert_eq!(
        frames,
        [(0, false, 1, true); 3],
        "the left draws nothing and asks for nothing; the right asks"
    );
}

/// A window whose rest crosses into the right output by 20 px, turned a quarter (wrot) so
/// that its turned frame lies on the left output alone: the right output, which its rest
/// reaches, draws no window and asks for no frame, frame after frame (the turn does not move);
/// the left draws it turned and asks for none either.
#[test]
fn a_turned_window_asks_no_frame_of_the_output_only_its_rest_reaches() {
    use std::f64::consts::FRAC_PI_2;
    let start = now();
    let _pin = Pin::at(start);
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let [id] = windows(&fixture)[..] else {
        panic!("one window");
    };
    let rest = Rect::new(
        Point::new(300.0, 300.0),
        koke_geom::Size::new(1000.0, 100.0).expect("a size"),
    )
    .expect("a rect");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rest)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state().windows().rect(id),
        Some(rest),
        "its client took the size"
    );
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    assert_eq!(
        fixture
            .state()
            .outputs_drawing(id)
            .collect::<std::collections::BTreeSet<_>>(),
        std::collections::BTreeSet::from([left, right]),
        "its rest reaches both outputs"
    );
    fixture.state_mut().fx_mut().set_rotation(id, FRAC_PI_2);

    let frames = three_frames(&mut fixture, start);

    assert_eq!(
        frames,
        [(1, false, 0, false); 3],
        "the left draws it turned; neither asks"
    );
}

/// The frames of the left output, 16 ms apart, around the quick restore of a window that rests
/// at `rest` and was minimized into `taskbar`: how far each draws the window squeezed (`None`:
/// not at all). The right output's frames are 33 ms apart, and its latest lies past the left's
/// next one at the restore: the left's first frame after it is for a time before its start. Each
/// output draws only the frames it asks for, and none asks for one more once nothing moves.
fn lefts_frames_of_a_restore(taskbar: (f64, f64), rest: (f64, f64)) -> Vec<Option<f64>> {
    let start = now();
    let ms = |ms| after(start, Duration::from_millis(ms));
    let pin = Pin::at(start);
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    fixture.bypass_trial_markers();
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let [id] = windows(&fixture)[..] else {
        panic!("one window");
    };
    let size = fixture.state().windows().rect(id).expect("placed").size();
    let rest = Rect::new(Point::new(rest.0, rest.1), size).expect("a rect");
    let place = Effect::Wm(WmOp::Place(id, rest));
    fixture.state_mut().apply_effect(place);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let button = koke_geom::Size::new(100.0, 30.0).expect("a size");
    let into = Rect::new(Point::new(taskbar.0, taskbar.1), button).expect("a rect");
    let mut defaults = TransitionDefaults::AT_ONCE;
    let squeeze = TransitionSpec {
        effect: EffectKind::Squeezimize,
        params: Some(EffectParams::Squeezimize { target: Some(into) }),
        ..fade(100)
    };
    defaults.set(crate::fx::Trigger::Minimize, Some(squeeze));
    fixture.state_mut().set_transition_defaults(defaults);
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let minimize = |fixture: &mut Fixture, on| {
        let op = WmOp::SetMinimized(id, on);
        fixture.state_mut().apply_effect(Effect::Wm(op));
        let asked = fixture.state_mut().take_redraw();
        assert!(asked.damage_of(left).is_some() && asked.damage_of(right).is_some());
    };

    minimize(&mut fixture, true);
    let mut last = Vec::new();
    for t in [16, 48, 80, 112] {
        last = vec![
            draw(&mut fixture, left, ms(t)).1,
            draw(&mut fixture, right, ms(t + 21)).1,
        ];
    }
    assert_eq!(last, [false, false], "it is minimized, and nothing moves");
    pin.set(ms(120));
    minimize(&mut fixture, false);

    let mut frames = Vec::new();
    let mut asks = [true, true];
    for t in 121..600 {
        if t % 16 == 0 && asks[0] {
            let (scene, again) = draw(&mut fixture, left, ms(t));
            let squeezed = |window: &crate::elements::scene::SceneWindow| {
                let squeeze = window.visual.as_ref().and_then(|v| v.squeeze);
                squeeze.map_or(0.0, |squeeze| squeeze.t)
            };
            frames.push(scene.windows.first().map(squeezed));
            asks[0] = again;
        }
        if t % 33 == 1 && t > 133 && asks[1] {
            asks[1] = draw(&mut fixture, right, ms(t)).1;
        }
    }
    assert_eq!(asks, [false, false], "it is restored, and nothing moves");
    frames
}

/// A window is restored soon after its minimize, from the time of the right output's latest
/// frame on, which lies past the left's next one. The left output draws the restore all the
/// same, whether the window rests on it, comes out of a taskbar there, or both.
#[test]
fn a_restore_that_starts_past_an_outputs_next_frame_is_drawn_there() {
    let on_the_left = lefts_frames_of_a_restore((300.0, 760.0), (300.0, 200.0));
    let comes = lefts_frames_of_a_restore((1700.0, 760.0), (300.0, 200.0));
    let goes = lefts_frames_of_a_restore((300.0, 760.0), (1700.0, 200.0));

    for (frames, rests) in [(&on_the_left, true), (&comes, true), (&goes, false)] {
        let on_its_way = |t: &&Option<f64>| t.is_some_and(|t| t > 0.0 && t < 1.0);
        assert!(frames.iter().filter(on_its_way).count() >= 3, "{frames:?}");
        assert_eq!(frames.last(), Some(&rests.then_some(0.0)), "{frames:?}");
    }
}
