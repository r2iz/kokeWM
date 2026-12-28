// SPDX-License-Identifier: GPL-3.0-or-later
//! A turned window's glass, which blurs through a mask drawn on the window's plane, where a
//! window is hidden: nothing of a hidden window shows through one, nor as one.

use super::super::ghosts::minimize;
use super::*;
use crate::fx::Tilt;

/// How far a window is turned, about its frame's middle.
const TURN: f64 = 0.2;

fn turn(s: &mut Session, client: &mut TestClient, id: WindowId) {
    let state = s.app.runtime.state_mut();
    state.fx_mut().set_rotation(id, TURN);
    state.redraw_scene();
    settle(s, client);
}

fn settle(s: &mut Session, client: &mut TestClient) {
    s.until(client, "the outputs settle", |s, _| {
        !s.app.runtime.state().redraw_pending() && s.settled()
    });
}

/// A clear glass that is turned over a hidden window blurs black in the capture, though the
/// output's glass is full of the window's light: the capture is, pixel for pixel, the one of the
/// same glass with no window behind it.
#[test]
fn a_turned_glass_over_a_hidden_window_shows_nothing_of_it() {
    let env = GpuTestEnv::new("a_turned_glass_over_a_hidden_window_shows_nothing_of_it");
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, HIDE_SECRET);
    let mut client = s.connect();
    let secret = map_secret(&mut s, &mut client, AT_FRAME);
    map_decorated_window(&mut s, &mut client);
    let id = s.app.runtime.state().windows().focus().expect("the glass");
    let size = (WINDOW.0 as u32, WINDOW.1 as u32);
    let glass = tinted_glass_decoration(size, 6.0, Color(0), None, None);
    dress(&mut s, &mut client, id, glass);
    turn(&mut s, &mut client, id);

    let capture = capture_output(&mut s, &mut client);
    let hidden = captured(&mut s, &mut client, capture);
    settle(&mut s, &mut client);
    let screen = s.screen(0, &second);
    let turned = s.app.runtime.state().window_projection(id).expect("a turn");
    // Of the bar, well over the hidden window.
    for (x, y) in within([AT_FRAME.0 + 16, AT_FRAME.1 + 12, 32, 10]) {
        let at = turned.map(Point::new(f64::from(x), f64::from(y)));
        let at = at.expect("on the output");
        let at = (at.x() as i32, at.y() as i32);
        let on_screen = bgr(&screen, (at.0 as usize, at.1 as usize));
        assert!(on_screen.iter().all(|&c| c > 100), "{at:?}: {on_screen:?}");
        // A glass's grain, on black, is a code at most.
        let shared = bgr_of(&hidden, at);
        assert!(shared.iter().all(|&c| c <= 1), "{at:?}: {shared:?}");
    }

    client.destroy_toplevel(secret).expect("it goes");
    let gone = client.sync();
    s.until(&mut client, "the window went", |_, c| c.is_synced(gone));
    settle(&mut s, &mut client);
    let bare = captured(&mut s, &mut client, capture);
    for at in within([0, 0, OUTPUT.0, OUTPUT.1]) {
        assert_eq!(bgr_of(&hidden, at), bgr_of(&bare, at), "{at:?}");
    }
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// A hidden glass window that is turned over another leaves only black: each pixel of the
/// capture is black, or what it is without the window.
#[test]
fn a_hidden_turned_glass_window_leaves_only_black() {
    let env = GpuTestEnv::new("a_hidden_turned_glass_window_leaves_only_black");
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, HIDE_SECRET);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    place(&mut s, &mut client, AT_FRAME);
    let capture = capture_output(&mut s, &mut client);
    let bare = captured(&mut s, &mut client, capture);

    let secret = map_decorated_window(&mut s, &mut client);
    client.set_app_id(secret, SECRET).expect("an app ID");
    client
        .fill(secret, [0, 0, 255, 255], [0, 0, WINDOW.0, WINDOW.1])
        .expect("a red commit");
    let id = s.app.runtime.state().windows().focus().expect("a window");
    let size = (WINDOW.0 as u32, WINDOW.1 as u32);
    let glass = barred_glass_decoration(size, 6.0, Color(0), GREEN);
    dress(&mut s, &mut client, id, glass);
    turn(&mut s, &mut client, id);

    let pixels = captured(&mut s, &mut client, capture);
    settle(&mut s, &mut client);
    let screen = s.screen(0, &second);
    let (mut black, mut red) = (0, 0);
    for at in within([0, 0, OUTPUT.0, OUTPUT.1]) {
        let (got, was) = (bgr_of(&pixels, at), bgr_of(&bare, at));
        assert!(got == [0; 3] || got == was, "{at:?}: {got:?} for {was:?}");
        black += u32::from(got != was);
        let on_screen = bgr(&screen, (at.0 as usize, at.1 as usize));
        red += u32::from(on_screen == [0, 0, 255]);
    }
    assert!(black > 1000, "over the other window: {black}");
    assert!(red > 2000, "the output shows it: {red}");
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// A hidden glass window closes as it is drawn then, turned by the user in its plane or in depth,
/// or on its way into a taskbar: each pixel of the capture is black, or what it is without the
/// window, while the output shows it fade.
#[test]
fn a_hidden_window_closing_as_it_is_drawn_leaves_only_black() {
    let env = GpuTestEnv::new("a_hidden_window_closing_as_it_is_drawn_leaves_only_black");
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, &[SLOW_FADES, HIDE_SECRET].concat());
    let mut client = s.connect();
    s.map_white_window(&mut client);
    place(&mut s, &mut client, AT_FRAME);
    let capture = capture_output(&mut s, &mut client);
    let bare = captured(&mut s, &mut client, capture);
    client.destroy_capture(capture);

    let tilt = Tilt::default().rotated(0.6, -0.4);
    let at = Size::new(24.0, 8.0).expect("a size");
    let taskbar = Rect::new(Point::new(20.0, 220.0), at).expect("a target");
    for (name, rotation, tilt, minimized) in [
        ("turned", 0.3, Tilt::default(), false),
        ("tilted", 0.2, tilt, false),
        ("squeezed", 0.0, Tilt::default(), true),
        ("squeezed as it was turned", 0.3, Tilt::default(), true),
    ] {
        let secret = map_decorated_window(&mut s, &mut client);
        client.set_app_id(secret, SECRET).expect("an app ID");
        client
            .fill(secret, [0, 0, 255, 255], [0, 0, WINDOW.0, WINDOW.1])
            .expect("a red commit");
        let id = s.app.runtime.state().windows().focus().expect("a window");
        let size = (WINDOW.0 as u32, WINDOW.1 as u32);
        let glass = barred_glass_decoration(size, 6.0, Color(0), GREEN);
        dress(&mut s, &mut client, id, glass);
        let state = s.app.runtime.state_mut();
        state.fx_mut().set_rotation(id, rotation);
        state.fx_mut().set_tilt(id, tilt);
        state.redraw_scene();
        settle(&mut s, &mut client);

        if minimized {
            minimize(&mut s, true, taskbar, 4_000);
            let before = s.app.stop.frames();
            s.until(&mut client, "it is on its way", |s, _| {
                s.app.stop.frames() > before + 20
            });
        }
        s.app.runtime.state_mut().animate_as_configured();
        client.destroy_toplevel(secret).expect("it goes");
        let gone = client.sync();
        let ghosts = |s: &Session| s.app.runtime.state().fx_under_way().ghosts;
        s.until(&mut client, "its ghost shows", |s, c| {
            c.is_synced(gone) && ghosts(s) == 1
        });
        let output = first_output(&s);
        let scene = s.app.runtime.state_mut().scene_for(output);
        let look = scene.ghosts.first().and_then(|ghost| ghost.look.as_ref());
        let squeezed = look.is_some_and(|look| look.visual.squeeze.is_some());
        assert_eq!(squeezed, minimized, "{name}: the premise");
        drop(scene);
        let capture = capture_output(&mut s, &mut client);
        let pixels = captured(&mut s, &mut client, capture);
        client.destroy_capture(capture);
        assert_eq!(ghosts(&s), 1, "{name}: it fades still");
        let screen = s.screen(0, &second);
        let (mut black, mut red) = (0, 0);
        for at in within([0, 0, OUTPUT.0, OUTPUT.1]) {
            let (got, was) = (bgr_of(&pixels, at), bgr_of(&bare, at));
            assert!(
                got == [0; 3] || got == was,
                "{name}: {at:?}: {got:?} for {was:?}"
            );
            black += u32::from(got != was);
            let [b, g, r] = bgr(&screen, (at.0 as usize, at.1 as usize));
            red += u32::from(r > 100 && b < r / 2 && g < r / 2);
        }
        assert!(black > 500, "{name}: over the other window: {black}");
        assert!(red > 1000, "{name}: the output shows it: {red}");
        s.app.runtime.state_mut().end_ghosts();
        settle(&mut s, &mut client);
    }
    drop(client);
    s.end();
    drop(second);
    env.finish();
}
