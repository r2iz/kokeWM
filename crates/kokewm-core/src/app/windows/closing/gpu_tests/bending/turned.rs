// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 of a window that closes turned: by a policy's own effect, or as the user turned it (wrot).
//! Its ghost is drawn as the live window turned so is, its frame's glass blurring what lies
//! behind it there, around the client alone too.

use super::*;
use crate::app::State;
use crate::app::windows::closing::testing::close_turned;
use crate::elements::ui::aero::GlassDrawn;
use crate::testkit::input_codes::{BTN_RIGHT, KEY_LEFTCTRL, KEY_LEFTMETA};
use crate::testkit::user_shaders::thinning;

const TURN: f32 = 0.3;

/// The largest difference of a channel across [`EDGE`] on row `y`.
fn contrast(image: &Image8, y: u32) -> u8 {
    let (a, b) = (image.rgba(EDGE as u32 - 1, y), image.rgba(EDGE as u32, y));
    (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0)
}

/// The row on which [`EDGE`] lies in the middle of the bar of window `id`, which is turned.
fn bars_row(state: &State, id: WindowId) -> u32 {
    row_at(state, id, 12.0)
}

/// The row on which [`EDGE`] lies `down` px below the top of the frame of window `id`, which is
/// turned.
fn row_at(state: &State, id: WindowId, down: f64) -> u32 {
    let frame = state.windows().rect(id).expect("a frame");
    let map = state.window_projection(id).expect("a turn");
    let back = map.inverse().expect("a turn back");
    let off = |y: &u32| {
        let at = back.map(Point::new(f64::from(EDGE), f64::from(*y) + 0.5));
        at.map_or(f64::MAX, |at| (at.y() - frame.top() - down).abs())
    };
    let rows = 0..DESK.1 as u32;
    let row = rows.min_by(|a, b| off(a).total_cmp(&off(b)));
    let row = row.expect("a row");
    assert!(off(&row) < 1.0, "{down} px down crosses the edge");
    row
}

#[test]
fn a_ghost_its_close_turns_keeps_the_blur_of_its_glass_on_the_gpu() {
    for under_client in [true, false] {
        let what = format!("closing-turned-glass-{under_client}");
        let mut gpu = desk(&what, Scale120::ONE);
        let mut client = gpu.fixture().connect().expect("a client");
        let behind = map_behind(&mut gpu, &mut client);
        let size = (WINDOW.0 as u32, WINDOW.1 as u32);
        let revision = glass_decoration(size, 6.0, Some(under_client), None);
        let (toplevel, id) = map_decorated(&mut gpu, &mut client, revision, AT);
        let fx = gpu.fixture().state_mut().fx_mut();
        fx.set_rotation(id, f64::from(TURN));
        let scene = scene_of(&mut gpu, MonotonicClock.now(), None);
        let live = shown(&mut gpu, &scene);
        let state = gpu.fixture().state_mut();
        let bar = bars_row(state, id);
        state.fx_mut().set_rotation(id, 0.0);
        close_turned(state, TURN);

        let start = close(&mut gpu, &mut client, toplevel);
        let scene = scene_of(&mut gpu, after(start, 40), None);
        assert_eq!(scene.ghosts.len(), 1, "{what}: its ghost");
        let ghost = shown(&mut gpu, &scene);
        assert_lies_as(&mut gpu, &what, &live, &ghost);
        let sharp = contrast(&ghost, 2);
        for (whose, image) in [("window", &live), ("ghost", &ghost)] {
            let blurred = contrast(image, bar);
            assert!(
                sharp > 0x80 && blurred < sharp / 4,
                "{what}: under the {whose}'s bar at {bar}: {blurred:#x} of {sharp:#x}"
            );
        }
        gpu.assert_corrected_once(&scene, &format!("{what}-corrected"));
        finish(gpu, client, &[toplevel, behind[1], behind[0]]);
    }
}

/// A ghost that a user's shader draws on its plane blurs through its glass's mask: the glass
/// around its translucent client alone leaves what lies behind the client sharp there too, its
/// window turned by the close effect or by the user.
#[test]
fn a_shaded_ghosts_glass_leaves_out_its_client_on_the_gpu() {
    for (whose, own) in [("the-effects", 0.0), ("the-users", TURN)] {
        for under_client in [true, false] {
            let what = format!("closing-shaded-glass-{whose}-{under_client}");
            let mut gpu = desk(&what, Scale120::ONE);
            install(&mut gpu);
            let mut client = gpu.fixture().connect().expect("a client");
            let behind = map_behind(&mut gpu, &mut client);
            let size = (WINDOW.0 as u32, WINDOW.1 as u32);
            let glass = glass_decoration(size, 6.0, Some(under_client), None);
            let (toplevel, id) = map_decorated(&mut gpu, &mut client, glass, AT);
            let all = [0, 0, WINDOW.0, WINDOW.1];
            client.fill(toplevel, [0x40; 4], all).expect("translucent");
            gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
            let state = gpu.fixture().state_mut();
            state.fx_mut().set_rotation(id, f64::from(TURN));
            let rows = [12.0, 24.0 + f64::from(WINDOW.1) / 2.0].map(|down| row_at(state, id, down));
            state.fx_mut().set_rotation(id, f64::from(own));
            // A window no frame has shown closes without a ghost.
            let scene = scene_of(&mut gpu, MonotonicClock.now(), None);
            shown(&mut gpu, &scene);
            let state = gpu.fixture().state_mut();
            close_turned(state, TURN - own);

            let start = close(&mut gpu, &mut client, toplevel);
            let scene = scene_of(&mut gpu, after(start, 40), Some(&thinning(1.0)));
            let [ghost] = &scene.ghosts[..] else {
                panic!("{what}: its ghost: {}", scene.ghosts.len());
            };
            let masked = matches!(ghost.glass.drawn, Some(GlassDrawn::Masked(_)));
            assert!(masked, "{what}: {:?}", ghost.glass.drawn);
            let image = shown(&mut gpu, &scene);
            let sharp = contrast(&image, 2);
            let [bar, inside] = rows.map(|row| contrast(&image, row));
            assert!(sharp > 0x80 && bar < sharp / 4, "{what}: the bar: {bar:#x}");
            let as_asked = match under_client {
                true => inside < sharp / 4,
                false => inside > sharp / 2,
            };
            assert!(
                as_asked,
                "{what}: behind the client: {inside:#x} of {sharp:#x}"
            );
            finish(gpu, client, &[toplevel, behind[1], behind[0]]);
        }
    }
}

/// The user's turns: in the plane, in depth, in both, and past the edge on to the window's back.
fn turns() -> [Turn; 4] {
    let tilt = |yaw, pitch| Tilt::default().rotated(yaw, pitch);
    [
        ("turned", 0.3, Tilt::default()),
        ("tilted", 0.0, tilt(0.5, -0.4)),
        ("both", -0.5, tilt(0.7, 0.3)),
        ("back", 0.2, tilt(2.5, 0.2)),
    ]
}

/// Windows of `state` close by a fade held at its start for 5 s: a ghost stays as its first
/// frame drew it.
fn close_held(state: &mut State) {
    let mut rule = close_rule(Built::Fade, 5000, None);
    rule.spec.curve = Some(Curve::Lut(vec![0.0, 0.0]));
    state.declare_animation_rules(vec![rule]);
}

/// Maps the window of a test, in `decoration`; whether its frame blurs.
fn map_dressed(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    decoration: &str,
) -> (ClientToplevel, WindowId, bool) {
    let size = (WINDOW.0 as u32, WINDOW.1 as u32);
    let (revision, glass) = match decoration {
        "bare" => {
            let (toplevel, id, frame) = map_white(gpu, client);
            let at = Rect::new(Point::new(AT.0, AT.1), frame.size()).expect("a frame");
            let state = gpu.fixture().state_mut();
            state.apply_effect(Effect::Wm(WmOp::Place(id, at)));
            return (toplevel, id, false);
        }
        "glass" => (glass_decoration(size, 6.0, Some(true), None), true),
        "glass-around" => (glass_decoration(size, 6.0, Some(false), None), true),
        _ => (rounded_frame(), false),
    };
    let (toplevel, id) = map_decorated(gpu, client, revision, AT);
    (toplevel, id, glass)
}

/// The last frame of a window the user turned and the first of its ghost show the same: its
/// frame, corners and shadow, its glass's blur, and no line around its client.
#[test]
fn a_window_the_user_turned_closes_where_its_last_frame_drew_it_on_the_gpu() {
    for (name, rotation, tilt) in turns() {
        for decoration in ["frame", "glass", "glass-around", "bare"] {
            let what = format!("closing-as-{name}-{decoration}");
            let mut gpu = desk(&what, Scale120::ONE);
            let mut client = gpu.fixture().connect().expect("a client");
            let behind = map_behind(&mut gpu, &mut client);
            let (toplevel, id, glass) = map_dressed(&mut gpu, &mut client, decoration);
            let state = gpu.fixture().state_mut();
            state.fx_mut().set_rotation(id, rotation);
            state.fx_mut().set_tilt(id, tilt);
            close_held(state);
            let scene = scene_of(&mut gpu, MonotonicClock.now(), None);
            let live = shown(&mut gpu, &scene);
            let bar = glass.then(|| bars_row(gpu.fixture().state(), id));

            let start = close(&mut gpu, &mut client, toplevel);
            let scene = scene_of(&mut gpu, after(start, 40), None);
            assert_eq!(scene.ghosts.len(), 1, "{what}: its ghost");
            let ghost = shown(&mut gpu, &scene);
            assert_lies_as(&mut gpu, &what, &live, &ghost);
            for (whose, image) in [("window", &live), ("ghost", &ghost)] {
                let (sharp, blurred) = (contrast(image, 2), bar.map(|bar| contrast(image, bar)));
                assert!(
                    sharp > 0x80 && blurred.is_none_or(|blurred| blurred < sharp / 4),
                    "{what}: under the {whose}'s bar at {bar:?}: {blurred:x?} of {sharp:#x}"
                );
            }
            gpu.assert_corrected_once(&scene, &format!("{what}-corrected"));
            finish(gpu, client, &[toplevel, behind[1], behind[0]]);
        }
    }
}

/// A policy's own bend of a window the user turned is laid over its turn as over the live
/// window's.
#[test]
fn a_policys_own_close_bends_a_window_the_user_turned_on_the_gpu() {
    for turn in turns() {
        for decoration in ["frame", "glass"] {
            bends_as_the_live_window(120, decoration, Some(turn));
        }
    }
}

/// A window the user tilted keeps its plane as its close squeezes it, and so does its glass: its
/// ghost has no mask drawn, which would take the room another ghost's needs, whichever of the
/// two closes first.
#[test]
fn a_tilted_windows_ghost_has_no_mask_drawn_on_the_gpu() {
    for tilted_first in [true, false] {
        let what = format!("closing-no-mask-{tilted_first}");
        let mut gpu = desk(&what, Scale120::ONE);
        let mut client = gpu.fixture().connect().expect("a client");
        let behind = map_behind(&mut gpu, &mut client);
        let mut open = [(5.0, 24.0), (120.0, 24.0)]
            .map(|at| map_decorated(&mut gpu, &mut client, glass_frame(), at));
        let state = gpu.fixture().state_mut();
        for (_, id) in open {
            publish(state, id, glass_frame());
        }
        let tilted = Tilt::default().rotated(0.5, -0.4);
        state.fx_mut().set_tilt(open[0].1, tilted);
        close_bent(state, Some(FAR));
        let scene = scene_of(&mut gpu, MonotonicClock.now(), None);
        shown(&mut gpu, &scene);

        if !tilted_first {
            open.reverse();
        }
        close(&mut gpu, &mut client, open[0].0);
        let start = close(&mut gpu, &mut client, open[1].0);
        limit(&mut gpu, Room::OneMask);
        let scene = scene_of(&mut gpu, after(start, 40), None);
        gpu.renderer()
            .borrow_mut()
            .set_offscreen_budget(koke_render::Renderer::OFFSCREEN_BUDGET);
        let mut drawn: Vec<_> = (scene.ghosts.iter())
            .map(|ghost| {
                let masked = matches!(ghost.glass.drawn, Some(GlassDrawn::Masked(_)));
                (masked, ghost.glass.glasses.len(), masks_drawn(ghost))
            })
            .collect();
        drawn.sort_unstable();
        assert_eq!(
            drawn,
            [(false, 1, 0), (true, 1, 1)],
            "{what}: the tilted one, then the other"
        );
        shown(&mut gpu, &scene);
        finish(gpu, client, &[open[0].0, open[1].0, behind[1], behind[0]]);
    }
}

/// A window that closes in the middle of the drag that turns it: its ghost keeps the turn of
/// that moment, whatever the rest of the drag does and once it is over.
#[test]
fn a_window_closed_as_it_is_dragged_round_leaves_its_ghost_so_on_the_gpu() {
    let what = "closing-in-a-turn";
    let mut gpu = desk(what, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let behind = map_behind(&mut gpu, &mut client);
    let (toplevel, id, _) = map_dressed(&mut gpu, &mut client, "frame");
    close_held(gpu.fixture().state_mut());
    let fixture = gpu.fixture();
    fixture.pointer_at(130.0, 63.0);
    fixture.key(KEY_LEFTMETA, true);
    fixture.key(KEY_LEFTCTRL, true);
    fixture.button(BTN_RIGHT, true);
    fixture.pointer_at(120.0, 90.0);
    assert!(fixture.state().fx().rotation(id) > 0.5, "the premise");
    let scene = scene_of(&mut gpu, MonotonicClock.now(), None);
    let live = shown(&mut gpu, &scene);

    let start = close(&mut gpu, &mut client, toplevel);
    for ends in [false, true] {
        let scene = scene_of(&mut gpu, after(start, 40), None);
        assert_eq!(scene.ghosts.len(), 1, "its ghost, the drag over: {ends}");
        let ghost = shown(&mut gpu, &scene);
        assert_lies_as(&mut gpu, what, &live, &ghost);
        let fixture = gpu.fixture();
        fixture.pointer_at(60.0, 120.0);
        fixture.button(BTN_RIGHT, false);
        fixture.pointer_at(120.0, 90.0);
        assert!(
            fixture.state().fx().turned().is_empty(),
            "nothing is turned"
        );
    }
    let fixture = gpu.fixture();
    fixture.key(KEY_LEFTCTRL, false);
    fixture.key(KEY_LEFTMETA, false);
    finish(gpu, client, &[toplevel, behind[1], behind[0]]);
}
