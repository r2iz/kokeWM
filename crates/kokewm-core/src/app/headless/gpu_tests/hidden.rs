// SPDX-License-Identifier: GPL-3.0-or-later
//! What a `[[capture.hide]]` rule hides, on the GPU (ADR-045): an output's capture is black
//! where the hidden window shows, through a glass in front of it and as it fades out too, while
//! the output shows it; everything else is as on the output; and the scene drawn for the
//! capture goes once nothing captures.

mod titles;
mod turned;

use std::time::Duration;

use koke_geom::{Point, Rect, Size};
use koke_gpu::testing::GpuTestEnv;
use koke_render::reference::Image8;
use koke_ui::{Color, Fill, Style};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;

use super::ghosts::closing_fade;
use super::losses::{first_output, glass_blurs};
use super::shares::{
    AT, BLUE, GREEN, INSET, RED, dress, frame_sized, green_shadow, map_decorated_window,
};
use super::{MAX_ITERATIONS, Session, WINDOW, bgr, shows, under_badge};
use crate::app::capture::redacted::KEPT;
use crate::app::census_keys::CAPTURE_REDACTED_SCENES;
use crate::app::clock::pinned::Pin;
use crate::app::effects::glass_tests::{barred_glass_decoration, tinted_glass_decoration};
use crate::app::policy::bridge::Effect;
use crate::app::transitions::{
    Animation, AnimationCurve, AnimationEffect, TransitionChoice, TransitionTarget,
};
use crate::app::window_layers::bent::testing::framed_casting;
use crate::app::windows::closing::testing::close_bent;
use crate::capture::Audience;
use crate::config::ModContext;
use crate::testkit::client::{
    ClientCapture, ClientToplevel, LayerSpec, PopupParent, PopupSpec, ShmContents, TestClient,
};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

const SECRET: &str = "org.example.Secret";
pub(super) const HIDE_SECRET: &str = "[[capture.hide]]\napp_id = \"org.example.Secret\"\n";
/// The first output's size, at scale 1.
const OUTPUT: (i32, i32) = (320, 240);

/// Where a dressed frame rests (`shares::dress`): a glass's, and the hidden window under it.
const AT_FRAME: (i32, i32) = (AT.0 as i32, AT.1 as i32);

/// `[x, y, w, h]` on the first output.
type Place = [i32; 4];

/// The session's configuration is `rules` from now on.
pub(super) fn configure(s: &mut Session, dir: &tempfile::TempDir, rules: &str) {
    std::fs::write(dir.path().join("config.toml"), rules).expect("a file");
    let state = s.app.runtime.state_mut();
    state.start_config(Some(dir.path().to_owned()), ModContext::Tty);
    assert!(state.config_load().refused.is_none());
}

/// The window focused last (the one mapped last) rests at `at`, and the outputs show it.
pub(super) fn place(s: &mut Session, client: &mut TestClient, at: (i32, i32)) -> WindowId {
    let id = s.app.runtime.state().windows().focus().expect("a window");
    move_to(s, client, id, at);
    id
}

/// Window `id` rests at `at`, and the outputs show it.
fn move_to(s: &mut Session, client: &mut TestClient, id: WindowId, at: (i32, i32)) {
    let state = s.app.runtime.state_mut();
    let size = Size::new(f64::from(WINDOW.0), f64::from(WINDOW.1)).expect("a size");
    let rect = Rect::new(Point::new(f64::from(at.0), f64::from(at.1)), size).expect("a rect");
    state.apply_effect(Effect::Wm(WmOp::Place(id, rect)));
    s.until(client, "it is placed", |s, _| {
        !s.app.runtime.state().redraw_pending() && s.settled()
    });
}

/// Maps a white window of [`SECRET`] at `at`.
pub(super) fn map_secret(
    s: &mut Session,
    client: &mut TestClient,
    at: (i32, i32),
) -> ClientToplevel {
    let toplevel = s.map_white_window(client);
    client.set_app_id(toplevel, SECRET).expect("an app ID");
    client.commit(toplevel).expect("a commit");
    place(s, client, at);
    toplevel
}

fn capture_output(s: &mut Session, client: &mut TestClient) -> ClientCapture {
    let capture = client
        .capture_output("HEADLESS-1", false)
        .expect("a session");
    s.until(client, "the session is told its buffers", |_, c| {
        c.capture_constraints(capture).is_some_and(|k| k.dones > 0)
    });
    capture
}

/// A frame of `capture`: its pixels.
fn captured(s: &mut Session, client: &mut TestClient, capture: ClientCapture) -> Vec<u8> {
    let state = s.app.runtime.state_mut();
    state.redraw_moved();
    frame_sized(s, client, capture, OUTPUT).0
}

fn bgr_of(pixels: &[u8], (x, y): (i32, i32)) -> [u8; 3] {
    let at = ((y * OUTPUT.0 + x) * 4) as usize;
    [pixels[at], pixels[at + 1], pixels[at + 2]]
}

fn within([x, y, w, h]: Place) -> impl Iterator<Item = (i32, i32)> {
    (y..y + h).flat_map(move |y| (x..x + w).map(move |x| (x, y)))
}

/// `pixels` are `screen`'s outside `hidden` (and the badge), and black in it.
fn assert_hidden(pixels: &[u8], screen: &Image8, hidden: &[Place]) {
    let inside = |(x, y): (i32, i32)| {
        let holds = |[l, t, w, h]: &Place| (*l..l + w).contains(&x) && (*t..t + h).contains(&y);
        hidden.iter().any(holds)
    };
    for (x, y) in within([0, 0, OUTPUT.0, OUTPUT.1]) {
        let got = bgr_of(pixels, (x, y));
        let on_screen = (x as usize, y as usize);
        if inside((x, y)) {
            assert_eq!(got, [0; 3], "({x}, {y}): hidden");
        } else if !under_badge(on_screen.0, on_screen.1) {
            assert_eq!(got, bgr(screen, on_screen), "({x}, {y}): as on the screen");
        }
    }
}

fn redacted_scenes(s: &Session) -> u64 {
    let census = s.app.runtime.state().census().snapshot();
    census.count(CAPTURE_REDACTED_SCENES)
}

/// A hidden window over another, with a popup that reaches out of it: the capture of the output
/// is black there and the output's own picture everywhere else, frame after frame; the output
/// shows the window. Without the rule the capture shows it again, and the scene drawn for it is
/// let go.
#[test]
fn a_hidden_window_is_black_in_an_outputs_capture_alone() {
    let env = GpuTestEnv::new("a_hidden_window_is_black_in_an_outputs_capture_alone");
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, HIDE_SECRET);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let beside = place(&mut s, &mut client, (100, 100));
    let secret = map_secret(&mut s, &mut client, (130, 120));
    let spec = PopupSpec::at((WINDOW.0 - 4, WINDOW.1 - 4), (16, 12));
    let popup = client
        .create_popup(PopupParent::Toplevel(secret), spec)
        .expect("a popup");
    client.commit_popup(popup).expect("a commit");
    s.until(&mut client, "the popup is configured", |_, c| {
        c.is_popup_configured(popup)
    });
    let (width, height) = spec.size;
    client
        .ack_popup_and_attach(popup, ShmContents::White { width, height })
        .expect("drawn");
    let drawn = client.sync();
    s.until(&mut client, "the popup shows", |s, c| {
        c.is_synced(drawn) && s.settled()
    });
    assert_eq!(redacted_scenes(&s), 0, "nothing captures");

    let hidden = [
        [130, 120, WINDOW.0, WINDOW.1],
        [130 + WINDOW.0 - 4, 120 + WINDOW.1 - 4, 16, 12],
    ];
    let capture = capture_output(&mut s, &mut client);
    for x in [100, 110, 90] {
        move_to(&mut s, &mut client, beside, (x, 100));
        let pixels = captured(&mut s, &mut client, capture);
        s.until(&mut client, "the outputs settle", |s, _| s.settled());
        let screen = s.screen(0, &second);
        for place in hidden {
            for (x, y) in within(place) {
                assert_eq!(
                    bgr(&screen, (x as usize, y as usize)),
                    [255; 3],
                    "({x}, {y})"
                );
            }
        }
        assert_hidden(&pixels, &screen, &hidden);
    }
    assert_eq!(redacted_scenes(&s), 1);

    configure(&mut s, &dir, "");
    let pixels = captured(&mut s, &mut client, capture);
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    shows(&pixels, &s.screen(0, &second)).expect("the screen");
    let later = (s.app.runtime.now().checked_add(KEPT)).expect("a time");
    let pin = Pin::at(later);
    s.app.runtime.maintain_for_test().expect("maintain");
    drop(pin);
    assert_eq!(redacted_scenes(&s), 0, "let go");
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// A clear glass over a hidden window blurs black in the capture, though the output's glass is
/// full of the window's light: the capture is, pixel for pixel, the one of the same glass with
/// no window behind it.
#[test]
fn a_glass_over_a_hidden_window_shows_nothing_of_it() {
    let env = GpuTestEnv::new("a_glass_over_a_hidden_window_shows_nothing_of_it");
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

    let capture = capture_output(&mut s, &mut client);
    let bar = [AT_FRAME.0 + 8, AT_FRAME.1 + 4, 40, 14];
    let hidden = captured(&mut s, &mut client, capture);
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    assert_eq!(redacted_scenes(&s), 1);
    let screen = s.screen(0, &second);
    for at in within(bar) {
        let on_screen = bgr(&screen, (at.0 as usize, at.1 as usize));
        assert!(on_screen.iter().all(|&c| c > 100), "{at:?}: {on_screen:?}");
        // A glass's grain, on black, is a code at most.
        let shared = bgr_of(&hidden, at);
        assert!(shared.iter().all(|&c| c <= 1), "{at:?}: {shared:?}");
    }

    client.destroy_toplevel(secret).expect("it goes");
    let gone = client.sync();
    s.until(&mut client, "the outputs settle", |s, c| {
        c.is_synced(gone) && !s.app.runtime.state().redraw_pending() && s.settled()
    });
    let bare = captured(&mut s, &mut client, capture);
    for at in within([0, 0, OUTPUT.0, OUTPUT.1]) {
        assert_eq!(bgr_of(&hidden, at), bgr_of(&bare, at), "{at:?}");
    }
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// A hidden window's title bar and border are black with it, and no shadow of its is drawn.
#[test]
fn a_hidden_windows_decoration_is_black_and_casts_no_shadow() {
    let env = GpuTestEnv::new("a_hidden_windows_decoration_is_black_and_casts_no_shadow");
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, HIDE_SECRET);
    let mut client = s.connect();
    let secret = map_decorated_window(&mut s, &mut client);
    client.set_app_id(secret, SECRET).expect("an app ID");
    client.commit(secret).expect("a commit");
    let bar = Style {
        fill: Some(Fill::Solid(BLUE)),
        shadows: Some(vec![green_shadow(INSET.0 as f32)]),
        ..Style::default()
    };
    let size = (WINDOW.0 as u32, WINDOW.1 as u32);
    let look = framed_casting(size, RED, Some(bar), vec![green_shadow(8.0)]);
    let id = s.app.runtime.state().windows().focus().expect("a window");
    dress(&mut s, &mut client, id, look);

    let capture = capture_output(&mut s, &mut client);
    let pixels = captured(&mut s, &mut client, capture);
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let screen = s.screen(0, &second);
    let corner = (AT_FRAME.0 as usize, AT_FRAME.1 as usize);
    assert_ne!(
        bgr(&screen, (corner.0 + 1, corner.1 + 10)),
        [0; 3],
        "its border"
    );
    assert_ne!(
        bgr(&screen, (corner.0 - 4, corner.1 + 40)),
        [0; 3],
        "its shadow"
    );
    for at in within([0, 0, OUTPUT.0, OUTPUT.1]) {
        assert_eq!(bgr_of(&pixels, at), [0; 3], "{at:?}");
    }
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// A hidden window that closes fades out on the output, and is black in its captures until it
/// has gone, whatever is behind it.
#[test]
fn a_hidden_windows_ghost_is_black_in_an_outputs_capture() {
    let env = GpuTestEnv::new("a_hidden_windows_ghost_is_black_in_an_outputs_capture");
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, HIDE_SECRET);
    closing_fade(&mut s, 2_000);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    place(&mut s, &mut client, (100, 100));
    let secret = map_secret(&mut s, &mut client, (130, 120));
    client.destroy_toplevel(secret).expect("it goes");
    // Where nothing is behind the ghost.
    let (mut seen, alone) = (0, (180, 160));
    for _ in 0..MAX_ITERATIONS {
        // In a capture the ghost does not change: each frame is a session's first.
        let capture = capture_output(&mut s, &mut client);
        let pixels = captured(&mut s, &mut client, capture);
        client.destroy_capture(capture);
        let screen = s.screen(0, &second);
        let fades = bgr(&screen, alone)[0];
        if fades == 0 || fades == 255 {
            continue;
        }
        for (x, y) in within([130, 120, WINDOW.0, WINDOW.1]) {
            assert_eq!(bgr_of(&pixels, (x, y)), [0; 3], "({x}, {y})");
        }
        assert_eq!(bgr_of(&pixels, (110, 110)), [255; 3], "the other window");
        seen += 1;
        if seen == 5 {
            break;
        }
    }
    assert_eq!(seen, 5, "the output showed the ghost meanwhile");
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// Maps a red window of [`SECRET`] in a clear glass, its client left out of it if `around`, and
/// closes it: the first output's capture while its ghost, which its close holds still, blurs what
/// is behind it. The window closes under the rules `closing`; `sharing` are saved before the
/// capture. It closes another when the
/// simulation jumped, which ends a ghost (a loop slower than `MAX_SIM_ADVANCE`).
fn capture_of_a_bent_ghost(
    s: &mut Session,
    client: &mut TestClient,
    dir: &tempfile::TempDir,
    [closing, sharing]: [&str; 2],
    around: bool,
) -> Vec<u8> {
    let ghosts = |s: &Session| s.app.runtime.state().fx_under_way().ghosts;
    let jumps = |s: &mut Session| s.app.runtime.state_mut().fx_mut().sim_jumps();
    for _ in 0..10 {
        configure(s, dir, closing);
        close_bent(s.app.runtime.state_mut(), Some(0.35));
        let secret = map_decorated_window(s, client);
        client.set_app_id(secret, SECRET).expect("an app ID");
        client
            .fill(secret, [0, 0, 255, 255], [0, 0, WINDOW.0, WINDOW.1])
            .expect("a red commit");
        let id = s.app.runtime.state().windows().focus().expect("a window");
        let size = (WINDOW.0 as u32, WINDOW.1 as u32);
        let glass = if around {
            tinted_glass_decoration(size, 6.0, Color(0), Some(false), None)
        } else {
            barred_glass_decoration(size, 6.0, Color(0), GREEN)
        };
        dress(s, client, id, glass);
        client.destroy_toplevel(secret).expect("it goes");
        let gone = client.sync();
        let (blurs, jumped) = (glass_blurs(s), jumps(s));
        s.until(client, "its ghost's glass blurs, or it ended", |s, c| {
            let ended = ghosts(s) == 0 && s.app.runtime.state().windows().rect(id).is_none();
            c.is_synced(gone) && (ended || glass_blurs(s) > blurs)
        });
        if sharing != closing {
            configure(s, dir, sharing);
        }
        // The ghost is held still: its frame is a capture session's first.
        let capture = capture_output(s, client);
        let pixels = captured(s, client, capture);
        client.destroy_capture(capture);
        if ghosts(s) == 1 {
            return pixels;
        }
        assert!(
            jumps(s) > jumped,
            "the ghost stays, unless the simulation jumped"
        );
    }
    panic!("the simulation jumped in every ghost");
}

/// A hidden glass window that a policy's own effect bends as it closes leaves nothing of itself
/// in a capture: no pixel of its contents, and none of what its glass blurs through a mask on
/// the bent mesh. Each pixel is black, or what it is without the window. So it is when the rule
/// is saved once the window bends away, and with a mask that leaves the client out. Without the
/// rule the same ghost shows in the capture.
#[test]
fn a_hidden_windows_bent_ghost_leaves_only_black_in_an_outputs_capture() {
    let env =
        GpuTestEnv::new("a_hidden_windows_bent_ghost_leaves_only_black_in_an_outputs_capture");
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    // Under where the bend holds the ghost.
    place(&mut s, &mut client, (130, 150));
    let capture = capture_output(&mut s, &mut client);
    let bare = captured(&mut s, &mut client, capture);
    client.destroy_capture(capture);

    for (rules, around, hidden) in [
        ([HIDE_SECRET; 2], false, true),
        (["", HIDE_SECRET], false, true),
        (["", ""], false, false),
        ([HIDE_SECRET; 2], true, true),
        (["", ""], true, false),
    ] {
        let pixels = capture_of_a_bent_ghost(&mut s, &mut client, &dir, rules, around);
        let of = |takes: fn([u8; 3], [u8; 3]) -> bool| {
            within([0, 0, OUTPUT.0, OUTPUT.1])
                .filter(|&at| takes(bgr_of(&pixels, at), bgr_of(&bare, at)))
                .count()
        };
        let black = of(|got, bare| got == [0; 3] && bare != [0; 3]);
        let shown = of(|got, bare| got != [0; 3] && got != bare);
        if hidden {
            assert_eq!(shown, 0, "{rules:?}, {around}: pixels of the ghost's");
            assert!(
                black > 100,
                "{rules:?}, {around}: black over the other window: {black}"
            );
        } else {
            assert!(shown > 1000, "the ghost shows, {around}: {shown}");
        }
        s.app.runtime.state_mut().end_ghosts();
        s.until(&mut client, "the outputs settle", |s, _| {
            !s.app.runtime.state().redraw_pending() && s.settled()
        });
    }
    drop(client);
    s.end();
    env.finish();
}

/// Closed windows and panels fade out for longer than a test takes.
pub(super) const SLOW_FADES: &str = r#"
[animations]
open = "none"
startup = "none"
close = { effect = "fade", duration_ms = 10000, curve = "linear" }
layer_fade = { duration_ms = 10000, curve = "linear" }
"#;

/// A window and a panel that nothing hid as they closed are black in the first capture after a
/// rule for each is saved, while the output shows them fade out.
#[test]
fn a_rule_saved_as_a_window_and_a_panel_fade_out_hides_their_ghosts() {
    let env = GpuTestEnv::new("a_rule_saved_as_a_window_and_a_panel_fade_out_hides_their_ghosts");
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, SLOW_FADES);
    let mut client = s.connect();
    let secret = map_secret(&mut s, &mut client, (10, 10));
    let spec = LayerSpec::centered(Layer::Overlay, (40, 30), KeyboardInteractivity::None);
    let panel = client.create_layer_surface(&spec).expect("a panel");
    s.until(&mut client, "the panel is configured", |_, c| {
        c.is_layer_configured(panel)
    });
    client.ack_layer_and_attach(panel).expect("mapped");
    let mapped = client.sync();
    s.until(&mut client, "the panel shows", |s, c| {
        c.is_synced(mapped) && !s.app.runtime.state().redraw_pending() && s.settled()
    });

    s.app.runtime.state_mut().animate_as_configured();
    client.destroy_toplevel(secret).expect("it goes");
    client.destroy_layer_surface(panel).expect("it goes");
    let (window_at, panel_at) = ((20, 20), (OUTPUT.0 / 2, OUTPUT.1 / 2));
    let fades = |s: &mut Session| {
        let screen = s.screen(0, &second);
        [window_at, panel_at].map(|(x, y)| bgr(&screen, (x as usize, y as usize))[0])
    };
    let fading = |shown: [u8; 2]| shown.iter().all(|shown| (1..255).contains(shown));
    for _ in 0..MAX_ITERATIONS {
        if fading(fades(&mut s)) {
            break;
        }
        s.iterate(Some(&mut client));
    }
    assert_eq!(s.app.runtime.state().fx_under_way().ghosts, 2);

    let hide = "[[capture.hide]]\nnamespace = \"kokewm-*\"\n";
    configure(&mut s, &dir, &[SLOW_FADES, HIDE_SECRET, hide].concat());
    let capture = capture_output(&mut s, &mut client);
    let pixels = captured(&mut s, &mut client, capture);
    let shown = fades(&mut s);
    assert!(fading(shown), "the output shows both: {shown:?}");
    for at in within([0, 0, OUTPUT.0, OUTPUT.1]) {
        assert_eq!(bgr_of(&pixels, at), [0; 3], "{at:?}");
    }
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// A hidden window that its client renames, draws anew and closes before any frame shows it so
/// fades out as it was drawn last: its ghost goes by the name of those contents too.
#[test]
fn a_ghost_goes_by_the_name_of_the_contents_drawn_last() {
    let env = GpuTestEnv::new("a_ghost_goes_by_the_name_of_the_contents_drawn_last");
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, &[SLOW_FADES, HIDE_SECRET].concat());
    let mut client = s.connect();
    let secret = map_secret(&mut s, &mut client, (10, 10));
    s.present_again(&mut client, secret);
    s.app.runtime.state_mut().animate_as_configured();
    client
        .set_app_id(secret, "org.example.Plain")
        .expect("an app ID");
    client
        .fill(secret, [0, 0, 0, 255], [0, 0, WINDOW.0, WINDOW.1])
        .expect("new contents");
    client.destroy_toplevel(secret).expect("it goes");
    let fades = |s: &mut Session| bgr(&s.screen(0, &second), (20, 20))[0];
    for _ in 0..MAX_ITERATIONS {
        if (1..255).contains(&fades(&mut s)) {
            break;
        }
        s.iterate(Some(&mut client));
    }
    assert_eq!(s.app.runtime.state().fx_under_way().ghosts, 1);

    let capture = capture_output(&mut s, &mut client);
    let pixels = captured(&mut s, &mut client, capture);
    let shown = fades(&mut s);
    assert!((1..255).contains(&shown), "the old contents fade: {shown}");
    for at in within([0, 0, OUTPUT.0, OUTPUT.1]) {
        assert_eq!(bgr_of(&pixels, at), [0; 3], "{at:?}");
    }
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// A window drawn anew under a harmless name while its old contents fade into the new ones is
/// black in the first capture after a rule for its old name is saved, until those have gone.
#[test]
fn a_rule_saved_during_a_crossfade_hides_the_old_contents() {
    let env = GpuTestEnv::new("a_rule_saved_during_a_crossfade_hides_the_old_contents");
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, "");
    let mut client = s.connect();
    let secret = map_secret(&mut s, &mut client, (100, 100));
    let id = s.app.runtime.state().windows().focus().expect("a window");
    let size = (s.app.runtime.state().windows().rect(id))
        .expect("its frame")
        .size();
    let to = Rect::new(Point::new(120.0, 110.0), size).expect("a rect");
    s.app.runtime.state_mut().apply_batch(vec![
        Effect::Transition(
            TransitionTarget::Resize(id),
            TransitionChoice::Declared(Animation {
                effect: AnimationEffect::Crossfade,
                duration: Duration::from_secs(10),
                curve: AnimationCurve::Linear,
            }),
        ),
        Effect::Wm(WmOp::Place(id, to)),
    ]);
    s.until(&mut client, "the old contents fade", |s, _| {
        s.app.runtime.state().fx().crossfade_image(id).is_some()
    });
    client
        .set_app_id(secret, "org.example.Plain")
        .expect("an app ID");
    client
        .fill(secret, [0, 0, 0, 255], [0, 0, WINDOW.0, WINDOW.1])
        .expect("new contents");
    let drawn = client.sync();
    s.until(&mut client, "the new contents came", |_, c| {
        c.is_synced(drawn)
    });

    configure(&mut s, &dir, HIDE_SECRET);
    let capture = capture_output(&mut s, &mut client);
    let pixels = captured(&mut s, &mut client, capture);
    let state = s.app.runtime.state();
    assert!(state.fx().crossfade_image(id).is_some(), "it fades still");
    for at in within([0, 0, OUTPUT.0, OUTPUT.1]) {
        assert_eq!(bgr_of(&pixels, at), [0; 3], "{at:?}");
    }

    // The first frame without the old contents may be the last for long: it is no longer black.
    let output = first_output(&s);
    let mut target = s.app.runtime.now();
    let state = s.app.runtime.state_mut();
    let after = loop {
        target = (target.checked_add(Duration::from_millis(50))).expect("a time");
        let scene = state.scene_at(output, target);
        let withheld = state.withheld_from(Audience::Share, &scene);
        if (scene.windows.iter()).all(|window| window.crossfade.is_none()) {
            break withheld;
        }
        assert!(!withheld.is_empty(), "it fades still");
    };
    assert!(after.is_empty(), "its own again");
    drop(client);
    s.end();
    env.finish();
}

/// One share goes on past the end of a hidden window: black as long as its ghost fades, then
/// what was behind it, though its client asks for the frame while the ghost is there and
/// nothing else changes.
#[test]
fn a_share_shows_what_was_behind_a_hidden_window_once_its_ghost_has_gone() {
    let env =
        GpuTestEnv::new("a_share_shows_what_was_behind_a_hidden_window_once_its_ghost_has_gone");
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, HIDE_SECRET);
    closing_fade(&mut s, 500);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    place(&mut s, &mut client, (100, 100));
    let secret = map_secret(&mut s, &mut client, (130, 120));
    let capture = capture_output(&mut s, &mut client);
    // Over the other window, and over nothing.
    let (over, alone) = ((150, 140), (180, 160));
    let (pixels, _) = frame_sized(&mut s, &mut client, capture, OUTPUT);
    assert_eq!(bgr_of(&pixels, over), [0; 3]);
    client.destroy_toplevel(secret).expect("it goes");
    // A frame that never came would end the test (`finish_capture`).
    loop {
        let (pixels, _) = frame_sized(&mut s, &mut client, capture, OUTPUT);
        assert_eq!(bgr_of(&pixels, alone), [0; 3]);
        match bgr_of(&pixels, over) {
            [0, 0, 0] => {}
            shown => {
                assert_eq!(shown, [255; 3], "the window behind it");
                break;
            }
        }
    }
    drop(client);
    s.end();
    env.finish();
}
