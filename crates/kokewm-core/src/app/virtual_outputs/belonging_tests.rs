// SPDX-License-Identifier: GPL-3.0-or-later
//! What a virtual output shows (ADR-051), without a renderer: only the windows that were put
//! on it, whatever else their size, a wait for a monitor or a size not yet taken brings over
//! its place; and a monitor shows none of them.

use std::time::Duration;

use koke_anim::Curve;
use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_time::{Clock as _, MonoTime};

use super::desk_tests::{NAME, area, come, go, holds, rect_of, send, window_at};
use crate::app::agent::Scope;
use crate::app::arrange::Batch;
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::focus::{FocusTarget, Hit};
use crate::app::policy::bridge::{Effect, policy_window};
use crate::app::presentation::{FrameId, Redraw};
use crate::fx::{EffectKind, EffectParams, TransitionDefaults, TransitionSpec, Trigger};
use crate::input::binding::Crossing;
use crate::input::{InputEvent, OutputId};
use crate::output::configure::HeadId;
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;
use crate::wm::interactive::{Interaction, ResizeEdges};
use crate::wm::ops::{WindowMode, WmOp};
use crate::wm::{Desk, WindowId};

/// A client with a window at (`x`, `y`) that it can draw again.
pub(super) fn drawn_window(
    fixture: &mut Fixture,
    x: f64,
    y: f64,
) -> (TestClient, ClientToplevel, WindowId) {
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let id = fixture.state().windows().focus().expect("a window");
    let rect = Rect::new(Point::new(x, y), rect_of(fixture, id).size()).expect("a rect");
    let place = Effect::Wm(WmOp::Place(id, rect));
    fixture.state_mut().apply_effect(place);
    (client, toplevel, id)
}

/// The client gives its window `width` x `height` pixels, as it likes.
fn grow(fixture: &mut Fixture, of: (&mut TestClient, ClientToplevel), width: i32, height: i32) {
    let (client, toplevel) = of;
    let contents = ShmContents::Sparse {
        width,
        height,
        stride: width * 4,
    };
    client.attach_shm(toplevel, contents).expect("a buffer");
    fixture.roundtrip(client).expect("a roundtrip");
}

/// The client binds the outputs it hears of: one round trip to hear, one for it to be done.
pub(super) fn bind_outputs(fixture: &mut Fixture, client: &mut TestClient) {
    fixture.roundtrip(client).expect("the outputs");
    fixture.roundtrip(client).expect("bound");
}

/// The client takes the size it was asked for last, or one of its own if it may choose.
pub(super) fn take_size(fixture: &mut Fixture, client: &mut TestClient, toplevel: ClientToplevel) {
    fixture.roundtrip(client).expect("a roundtrip");
    let asked = client.last_configure(toplevel).expect("a configure");
    let (width, height) = match asked.size {
        (0, 0) => (300, 200),
        size => size,
    };
    let contents = ShmContents::Sparse {
        width,
        height,
        stride: width * 4,
    };
    client
        .ack_configure_and_attach_shm(toplevel, contents)
        .expect("a buffer");
    fixture.roundtrip(client).expect("a roundtrip");
}

/// The windows the next frame of output `on` draws.
pub(super) fn drawn_on(fixture: &mut Fixture, on: OutputId) -> Vec<WindowId> {
    let scene = fixture.state_mut().scene_for(on);
    let windows = fixture.state().windows();
    let id_of = |window| {
        let found = windows.iter().find(|(_, record)| record.window() == window);
        found.map(|(id, _)| id).expect("a window there is")
    };
    scene.windows.iter().map(|w| id_of(&w.window)).collect()
}

/// The window a click at `at` goes to.
pub(super) fn hit_at(fixture: &Fixture, at: Point<f64, GlobalLogical>) -> Option<WindowId> {
    let state = fixture.state();
    match state.hit_on(state.outputs.desk_at(at), at)? {
        Hit::Surface {
            target: FocusTarget::Window(id),
            ..
        }
        | Hit::Decoration(id, _) => Some(id),
        _ => None,
    }
}

/// Window `id` is on output `on` alone: it is drawn there and nowhere else, a click where it
/// overlaps any other goes past it, and it counts as on no other.
#[track_caller]
pub(super) fn assert_only_on(fixture: &mut Fixture, id: WindowId, on: Option<OutputId>) {
    let rect = rect_of(fixture, id);
    let outputs: Vec<OutputId> = fixture.state().outputs.iter().map(|(id, _)| id).collect();
    for output in outputs {
        let here = on == Some(output);
        let drawn = drawn_on(fixture, output).contains(&id);
        assert_eq!(drawn, here, "drawn on {output:?}, {rect:?}");
        let there = area(fixture, output);
        if !here && let Some(shared) = rect.intersection(&there) {
            let middle = Point::new(
                shared.left() + shared.width() / 2.0,
                shared.top() + shared.height() / 2.0,
            );
            assert_ne!(hit_at(fixture, middle), Some(id), "hit on {output:?}");
        }
    }
    let state = fixture.state();
    assert_eq!(state.windows().output_of(id), on, "the output it is on");
    let told = state.window_outputs(id);
    assert_eq!(told.primary, on, "the output that paces it");
    assert!(
        told.drawn_on.iter().all(|output| Some(*output) == on),
        "its surfaces are on {:?}",
        told.drawn_on
    );
}

/// With no monitor to go back to, the windows of a virtual output that ends wait for one: the
/// next virtual output, which lies in the same place, shows none of them.
#[test]
fn a_window_that_waits_for_a_monitor_is_on_no_later_virtual_output() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (_app, window) = window_at(&mut fixture, 100.0, 100.0);
    let monitor = fixture.output_id();
    let frame = fixture.state().output_frame(monitor).expect("a frame");
    let (first, made) = come(&mut fixture);
    send(&mut fixture, window);
    let shared = area(&fixture, made);
    assert_only_on(&mut fixture, window, Some(made));

    assert!(fixture.state_mut().remove_output(monitor));
    fixture.follow_virtual_outputs();
    assert_only_on(&mut fixture, window, Some(made));
    go(&mut fixture, first);
    let (_, next) = come(&mut fixture);
    assert_eq!(area(&fixture, next), shared, "it lies where the first did");
    assert_only_on(&mut fixture, window, None);

    let back = fixture.plug_output("fixture-2", frame, HeadId(7));
    assert_only_on(&mut fixture, window, Some(back));
    let rect = rect_of(&fixture, window);
    assert!(holds(area(&fixture, back), rect), "{rect:?}");
}

/// A window of a monitor that is as wide as the way to a virtual output shows nothing there.
#[test]
fn a_window_that_reaches_over_a_virtual_output_is_not_on_it() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
    let monitor = fixture.output_id();
    let (_, made) = come(&mut fixture);

    grow(&mut fixture, (&mut app, toplevel), 7680, 300);

    let there = area(&fixture, made);
    assert!(rect_of(&fixture, window).intersects(&there), "{there:?}");
    assert_only_on(&mut fixture, window, Some(monitor));
    let entered = app.entered_output_names(toplevel);
    assert_eq!(entered, ["fixture-1"]);

    send(&mut fixture, window);
    assert_only_on(&mut fixture, window, Some(made));
    fixture
        .state_mut()
        .send_window(window, None, Some("fixture-1"))
        .expect("sent back");
    assert_only_on(&mut fixture, window, Some(monitor));
}

/// Nor does a window of a virtual output show on a monitor it reaches, nor on another virtual
/// output.
#[test]
fn a_window_of_a_virtual_output_is_on_no_monitor() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
    let (_, made) = come(&mut fixture);
    send(&mut fixture, window);
    let (_, other) = come(&mut fixture);
    let apart = area(&fixture, other).left() - area(&fixture, made).left();
    grow(&mut fixture, (&mut app, toplevel), apart as i32 + 200, 300);
    assert!(rect_of(&fixture, window).intersects(&area(&fixture, other)));
    assert_only_on(&mut fixture, window, Some(made));

    let back = Rect::new(Point::new(300.0, 100.0), rect_of(&fixture, window).size());
    let place = WmOp::PlaceOn(window, back.expect("a rect"), Desk::Virtual(made));
    fixture.state_mut().apply_effect(Effect::Wm(place));
    let monitor = area(&fixture, fixture.output_id());
    assert!(rect_of(&fixture, window).intersects(&monitor));
    assert_only_on(&mut fixture, window, Some(made));
}

/// Output `on` draws a frame for `ms` after `start`: whether it asks for the next one.
fn draws_on(fixture: &mut Fixture, on: OutputId, start: MonoTime, ms: u64) -> bool {
    let state = fixture.state_mut();
    let target = start.checked_add(Duration::from_millis(ms));
    state.scene_at(on, target.expect("a time"));
    state.take_redraw();
    state.output_redrawn(on, Redraw::Submitted(FrameId(ms)));
    state.take_redraw().animating.contains(&on)
}

/// Where a window goes that is minimized is not told ahead, so every output of its desk draws on
/// until it is there; one of another desk does not, though the window goes to its very place.
#[test]
fn a_window_on_its_way_asks_no_frame_of_an_output_of_another_desk() {
    for shared in [false, true] {
        let start = MonotonicClock.now();
        let _clock = Pin::at(start);
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        fixture.bypass_trial_markers();
        let (_app, window) = window_at(&mut fixture, 200.0, 100.0);
        let (_, made) = come(&mut fixture);
        if shared {
            send(&mut fixture, window);
        }
        let monitors = fixture.output_ids();
        let [left, right] = monitors[..2] else {
            panic!("two monitors: {monitors:?}");
        };
        let over = area(&fixture, if shared { left } else { made });
        let button = Size::new(100.0, 30.0).expect("a size");
        let squeeze = TransitionSpec {
            effect: EffectKind::Squeezimize,
            duration: Duration::from_millis(300),
            curve: Curve::wf_linear(),
            params: Some(EffectParams::Squeezimize {
                target: Rect::new(Point::new(over.left() + 100.0, 600.0), button).ok(),
            }),
        };
        let mut defaults = TransitionDefaults::AT_ONCE;
        defaults.set(Trigger::Minimize, Some(squeeze));
        let state = fixture.state_mut();
        state.set_transition_defaults(defaults);
        state.apply_effect(Effect::Wm(WmOp::SetMinimized(window, true)));

        for ms in [16, 150, 280] {
            let asks = [left, right, made].map(|on| draws_on(&mut fixture, on, start, ms));
            assert_eq!(
                asks,
                [!shared, !shared, shared],
                "{ms} ms, shared: {shared}"
            );
        }
    }
}

/// A window that goes to the other side, sent or taken there, waits on its own for its client to
/// take the size it has there. No output asks for a frame for it until then, and after that none of
/// the side it left; nor does any once it is there.
#[test]
fn a_window_that_waits_to_go_over_asks_frames_of_the_side_it_goes_to() {
    let ways = [(false, false), (false, true), (true, false), (true, true)];
    for (back, by_hand) in ways {
        let case = format!("back: {back}, by hand: {by_hand}");
        let start = MonotonicClock.now();
        let _clock = Pin::at(start);
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        let (_, made) = come(&mut fixture);
        bind_outputs(&mut fixture, &mut app);
        let monitors = fixture.output_ids();
        let [left, right] = monitors[..2] else {
            panic!("two monitors: {monitors:?}");
        };
        let (mut here, mut there) = (left, made);
        if back {
            send(&mut fixture, window);
            (here, there) = (made, left);
        }
        set_mode(&mut fixture, window, WindowMode::Maximized);
        take_size(&mut fixture, &mut app, toplevel);
        let from = rect_of(&fixture, window);
        if by_hand {
            take_hold(&mut fixture, window, here);
            point_at(&mut fixture, there, 400.0, 300.0);
            fixture.button(BTN_LEFT, false);
        } else if back {
            let state = fixture.state_mut();
            let sent = state.send_window(window, None, Some("fixture-1"));
            sent.expect("sent back");
        } else {
            send(&mut fixture, window);
        }
        let crossfade = TransitionSpec {
            effect: EffectKind::Crossfade,
            duration: Duration::from_millis(300),
            curve: Curve::wf_linear(),
            params: None,
        };
        let fx = fixture.state_mut().fx_mut();
        let seeded = fx.seed_crossfade(window, from, &crossfade, start);
        assert!(seeded.is_some(), "{case}");
        let ask = |fixture: &mut Fixture, ms| {
            [left, right, made].map(|on| draws_on(fixture, on, start, ms))
        };
        assert_eq!(rect_of(&fixture, window), from, "{case}: it waits");
        assert_eq!(ask(&mut fixture, 0), [false; 3], "{case}: it waits");

        take_size(&mut fixture, &mut app, toplevel);

        assert_eq!(fixture.state().windows().output_of(window), Some(there));
        for ms in [16, 150, 280] {
            let [on_left, on_right, on_made] = ask(&mut fixture, ms);
            let (goes_to, left_behind) = if back {
                (on_left, on_made)
            } else {
                (on_made, on_left || on_right)
            };
            assert!(goes_to, "{case}, {ms} ms");
            assert!(!left_behind, "{case}, {ms} ms");
        }
        assert_eq!(ask(&mut fixture, 320), [false; 3], "{case}: it is there");
    }
}

/// A dialog of a window goes where it is, and is drawn nowhere else.
#[test]
fn a_dialog_is_on_the_output_of_its_window() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
    let (_, made) = come(&mut fixture);
    send(&mut fixture, window);

    let dialog = app.create_toplevel_without_commit().expect("a toplevel");
    app.set_parent(dialog, toplevel).expect("a parent");
    app.commit(dialog).expect("a commit");
    fixture.roundtrip(&mut app).expect("a roundtrip");
    app.ack_configure_and_attach(dialog).expect("a buffer");
    fixture.roundtrip(&mut app).expect("a roundtrip");

    let windows = fixture.state().windows();
    let dialog = windows.iter().map(|(id, _)| id).find(|id| *id != window);
    assert_only_on(&mut fixture, dialog.expect("a dialog"), Some(made));
}

/// The dialog of a window that was put there with it has no size yet: it shows where its window
/// is by then, whether the user sent that back or the share ended.
#[test]
fn a_dialog_that_is_yet_to_show_leaves_with_its_window() {
    for ends in [false, true] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        let monitor = fixture.output_id();
        let (of, made) = come(&mut fixture);
        bind_outputs(&mut fixture, &mut app);
        send(&mut fixture, window);
        let dialog = app.create_toplevel_without_commit().expect("a toplevel");
        app.set_parent(dialog, toplevel).expect("a parent");
        app.commit(dialog).expect("a commit");
        fixture.roundtrip(&mut app).expect("a roundtrip");
        let windows = fixture.state().windows();
        let new = windows.iter().map(|(id, _)| id).find(|id| *id != window);
        let new = new.expect("a dialog");
        assert_eq!(windows.desk(new), Desk::Virtual(made), "placed there");

        if ends {
            go(&mut fixture, of);
        } else {
            let state = fixture.state_mut();
            let back = state.send_window(window, None, Some("fixture-1"));
            back.expect("sent back");
        }
        app.ack_configure_and_attach(dialog).expect("a buffer");
        fixture.roundtrip(&mut app).expect("a roundtrip");

        assert_only_on(&mut fixture, new, Some(monitor));
        let rect = rect_of(&fixture, new);
        assert!(holds(area(&fixture, monitor), rect), "{ends}: {rect:?}");
    }
}

/// A dialog that shows while its window is on its way back to the monitors, its client yet to take
/// a size, is on them.
#[test]
fn a_dialog_of_a_window_on_its_way_back_shows_on_the_monitors() {
    // Whether the dialog was placed before the window was sent.
    for placed in [true, false] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        let monitor = fixture.output_id();
        let (_, made) = come(&mut fixture);
        bind_outputs(&mut fixture, &mut app);
        send(&mut fixture, window);
        set_mode(&mut fixture, window, WindowMode::Maximized);
        take_size(&mut fixture, &mut app, toplevel);
        let dialog = app.create_toplevel_without_commit().expect("a toplevel");
        app.set_parent(dialog, toplevel).expect("a parent");
        if placed {
            app.commit(dialog).expect("a commit");
        }
        fixture.roundtrip(&mut app).expect("a roundtrip");
        let state = fixture.state_mut();
        let name = state.outputs.get(monitor).expect("there").output.name();
        state.send_window(window, None, Some(&name)).expect("sent");
        assert_eq!(state.windows().desk(window), Desk::Virtual(made));
        if !placed {
            app.commit(dialog).expect("a commit");
            fixture.roundtrip(&mut app).expect("a roundtrip");
        }
        app.ack_configure_and_attach(dialog).expect("a buffer");
        fixture.roundtrip(&mut app).expect("a roundtrip");

        let windows = fixture.state().windows();
        let new = windows.iter().map(|(id, _)| id).find(|id| *id != window);
        let new = new.expect("a dialog");
        assert_only_on(&mut fixture, new, Some(monitor));
        take_size(&mut fixture, &mut app, toplevel);
        for id in [window, new] {
            assert_only_on(&mut fixture, id, Some(monitor));
        }
    }
}

/// A client cannot put its own window on a virtual output, by naming it for its fullscreen; the
/// user's send of a fullscreen window does.
#[test]
fn a_client_does_not_take_its_window_to_a_virtual_output() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
    let monitor = fixture.output_id();
    let (_, made) = come(&mut fixture);
    bind_outputs(&mut fixture, &mut app);
    fixture.roundtrip(&mut app).expect("its name");

    app.set_fullscreen_on(toplevel, NAME).expect("a request");
    take_size(&mut fixture, &mut app, toplevel);
    let windows = fixture.state().windows();
    assert_eq!(windows.mode(window), Some(WindowMode::Fullscreen));
    assert_only_on(&mut fixture, window, Some(monitor));

    send(&mut fixture, window);
    take_size(&mut fixture, &mut app, toplevel);
    assert_only_on(&mut fixture, window, Some(made));
    assert_eq!(rect_of(&fixture, window), area(&fixture, made));
}

/// A window whose client has yet to take a size is where it goes to all the same once the
/// share ends, however late the client answers.
#[test]
fn a_size_taken_late_brings_no_window_back_to_an_output_that_went() {
    for answers in [true, false] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        let monitor = fixture.output_id();
        let (of, _) = come(&mut fixture);
        bind_outputs(&mut fixture, &mut app);
        send(&mut fixture, window);
        let state = fixture.state_mut();
        state.resize_window(window, (400.0, 300.0)).expect("asked");
        go(&mut fixture, of);
        assert_only_on(&mut fixture, window, Some(monitor));

        settle(&mut fixture, answers.then_some((&mut app, toplevel)));

        assert_only_on(&mut fixture, window, Some(monitor));
        let rect = rect_of(&fixture, window);
        assert!(holds(area(&fixture, monitor), rect), "{answers}: {rect:?}");
        assert_eq!(rect.width() == 400.0, answers, "{rect:?}");
    }
}

/// Nor does going back to a place it never had a size at: it started maximized.
#[test]
fn a_window_without_a_size_of_its_own_comes_back_from_an_output_that_went() {
    for answers in [true, false] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        let monitor = fixture.output_id();
        let (of, made) = come(&mut fixture);
        bind_outputs(&mut fixture, &mut app);
        send(&mut fixture, window);
        let set = |fixture: &mut Fixture, mode| {
            let op = Effect::Wm(WmOp::SetMode(window, mode));
            fixture.state_mut().apply_effect(op);
        };
        set(&mut fixture, WindowMode::Maximized);
        take_size(&mut fixture, &mut app, toplevel);
        let corner = area(&fixture, made).origin();
        let nothing = Size::new(0.0, 0.0).expect("no size");
        let place = Rect::new(Point::new(corner.x() + 60.0, corner.y() + 40.0), nothing);
        let windows = &mut fixture.state_mut().windows;
        windows.forget_restore(window);
        windows.remember_restore(window, place.expect("a rect"));
        set(&mut fixture, WindowMode::Normal);
        go(&mut fixture, of);

        settle(&mut fixture, answers.then_some((&mut app, toplevel)));

        assert_only_on(&mut fixture, window, Some(monitor));
        let at = rect_of(&fixture, window).origin();
        let there = area(&fixture, monitor);
        assert!(there.contains_point(at), "{answers}: {at:?}");
    }
}

/// A size the client has yet to take waits where the virtual output goes: a monitor that comes
/// moves it on.
#[test]
fn a_size_taken_late_is_where_the_virtual_output_went() {
    for answers in [true, false] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        let (_, made) = come(&mut fixture);
        bind_outputs(&mut fixture, &mut app);
        send(&mut fixture, window);
        let before = (area(&fixture, made), rect_of(&fixture, window));
        let state = fixture.state_mut();
        state.resize_window(window, (400.0, 300.0)).expect("asked");
        let monitor = area(&fixture, fixture.output_id());
        let beside = Point::new(monitor.right() as i32, 0);
        let mode = Size::new(3840, 2160).expect("a size");
        let frame = OutputFrame::new(beside, mode, Scale120::ONE, Transform::Normal);
        fixture.plug_output("fixture-2", frame.expect("a frame"), HeadId(7));
        fixture.follow_virtual_outputs();
        let there = area(&fixture, made);
        let moved = there.left() - before.0.left();
        assert!(moved >= before.0.width(), "{there:?}");

        settle(&mut fixture, answers.then_some((&mut app, toplevel)));

        assert_only_on(&mut fixture, window, Some(made));
        let rect = rect_of(&fixture, window);
        assert_eq!(rect.left(), before.1.left() + moved, "{answers}");
        assert_eq!(rect.width() == 400.0, answers, "{rect:?}");
    }
}

/// Nor does a send to it, or a maximize on it, that the client has yet to take.
#[test]
fn a_send_taken_late_brings_no_window_to_an_output_that_went() {
    for answers in [true, false] {
        for first in [WindowMode::Maximized, WindowMode::Fullscreen] {
            let mut fixture = Fixture::new().expect("a fixture");
            let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
            let monitor = fixture.output_id();
            fixture
                .state_mut()
                .apply_effect(Effect::Wm(WmOp::SetMode(window, first)));
            take_size(&mut fixture, &mut app, toplevel);
            let covers = rect_of(&fixture, window);
            let (of, _) = come(&mut fixture);
            bind_outputs(&mut fixture, &mut app);
            send(&mut fixture, window);
            go(&mut fixture, of);

            settle(&mut fixture, answers.then_some((&mut app, toplevel)));

            assert_only_on(&mut fixture, window, Some(monitor));
            let rect = rect_of(&fixture, window);
            assert_eq!(rect.origin(), covers.origin(), "{answers}, {first:?}");
        }
    }
}

/// The client answers, or else the time a batch waits for it passes.
pub(super) fn settle(fixture: &mut Fixture, answers: Option<(&mut TestClient, ClientToplevel)>) {
    if let Some((client, toplevel)) = answers {
        take_size(fixture, client, toplevel);
        return;
    }
    let state = fixture.state_mut();
    let later = state.clock.now().checked_add(Duration::from_secs(1));
    state.apply_due_batches(later.expect("a time"));
}

/// The place a maximized window goes back to is on the output it is on, wherever it was
/// maximized.
#[test]
fn a_window_brought_back_does_not_go_back_to_the_virtual_output() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
    let monitor = fixture.output_id();
    let (_, made) = come(&mut fixture);
    send(&mut fixture, window);
    let place = rect_of(&fixture, window);
    // As a drag from there to a monitor's edge remembers it.
    let state = fixture.state_mut();
    state.windows.remember_restore(window, place);
    state
        .send_window(window, None, Some("fixture-1"))
        .expect("back");
    let mode = |fixture: &mut Fixture, mode| {
        let op = Effect::Wm(WmOp::SetMode(window, mode));
        fixture.state_mut().apply_effect(op);
    };
    mode(&mut fixture, WindowMode::Maximized);
    take_size(&mut fixture, &mut app, toplevel);
    fixture.state_mut().windows.forget_restore(window);
    fixture.state_mut().windows.remember_restore(window, place);
    mode(&mut fixture, WindowMode::Normal);
    take_size(&mut fixture, &mut app, toplevel);

    assert_ne!(fixture.state().windows().output_of(window), Some(made));
    assert_only_on(&mut fixture, window, Some(monitor));
    let rect = rect_of(&fixture, window);
    assert!(holds(area(&fixture, monitor), rect), "{rect:?}");
}

/// The user drags a window where the pointer is, from a virtual output and onto one.
#[test]
fn a_drag_takes_a_window_with_the_pointer() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
    grow(&mut fixture, (&mut app, toplevel), 400, 300);
    let monitor = fixture.output_id();
    let (_, made) = come(&mut fixture);
    point_at(&mut fixture, monitor, 400.0, 350.0);
    fixture.button(BTN_LEFT, true);
    let moving = Interaction::Move;
    let state = fixture.state_mut();
    assert!(state.begin_interactive(window, moving, BTN_LEFT));
    // Its corner is past the edge of the output the pointer is on.
    point_at(&mut fixture, made, 20.0, 20.0);
    assert_only_on(&mut fixture, window, Some(made));
    point_at(&mut fixture, monitor, 20.0, 20.0);
    assert_only_on(&mut fixture, window, Some(monitor));
    fixture.button(BTN_LEFT, false);
    assert_only_on(&mut fixture, window, Some(monitor));
}

/// How the user has hold of a window.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Hold {
    Move,
    Resize,
    /// Its client asks for the move once the pointer went on from the press.
    MoveAskedLate,
}

/// While an agent works the user's mouse goes on from where the user had it, but not with a window
/// that the user took hold of where a program had put the pointer since: that stays on its side.
#[test]
fn a_window_held_where_a_program_put_the_pointer_stays_on_its_side() {
    let holds = [Hold::Move, Hold::Resize, Hold::MoveAskedLate];
    // The user had the pointer on the virtual output, if the window is not, at its left edge or
    // in its middle, and moves it to the left or to the right first.
    let ways = [(false, -1.0), (false, 1.0), (true, 1.0)];
    for (hold, (shared, by)) in holds.into_iter().flat_map(|h| ways.map(|way| (h, way))) {
        let case = format!("{hold:?}, shared: {shared}, {by}");
        let mut fixture = Fixture::new().expect("a fixture");
        let (_other, agents) = window_at(&mut fixture, 700.0, 500.0);
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        grow(&mut fixture, (&mut app, toplevel), 400, 300);
        let monitor = fixture.output_id();
        let (_, made) = come(&mut fixture);
        let state = fixture.state_mut();
        let peer = state.agent_connect(200).expect("an agent");
        (state.agent_propose(peer, Scope::Window(agents))).expect("asked");
        point_at(&mut fixture, monitor, 600.0, 400.0);
        let side = if shared {
            send(&mut fixture, window);
            made
        } else {
            fixture.state_mut().cross_on_a_binding(Crossing::Pointer);
            if by < 0.0 {
                point_at(&mut fixture, made, 0.0, 300.0);
            }
            assert_eq!(fixture.state().pointer_output(), Some(made));
            monitor
        };

        let corner = rect_of(&fixture, window).origin();
        let state = fixture.state_mut();
        state.warp_cursor(Point::new(corner.x() + 20.0, corner.y() + 20.0));
        assert_eq!(state.pointer_output(), Some(side), "{case}: put there");
        fixture.button(BTN_LEFT, true);
        fixture.roundtrip(&mut app).expect("the press");
        if hold == Hold::MoveAskedLate {
            fixture.pointer_by(by, 0.0);
            app.request_move(toplevel).expect("a request");
            fixture.roundtrip(&mut app).expect("asked");
        } else {
            let resize = Interaction::Resize(ResizeEdges {
                right: true,
                bottom: true,
                ..ResizeEdges::default()
            });
            let how = [Interaction::Move, resize][usize::from(hold == Hold::Resize)];
            let state = fixture.state_mut();
            assert!(state.begin_interactive(window, how, BTN_LEFT));
        }
        assert_eq!(fixture.state().interactive.window(), Some(window), "{case}");
        for by in [by, 30.0 * by] {
            fixture.pointer_by(by, 0.0);
            let on = fixture.state().pointer_output();
            assert_eq!(on, Some(side), "{case}: the pointer");
            assert_only_on(&mut fixture, window, Some(side));
        }
        if hold == Hold::Move {
            let there = rect_of(&fixture, window).left();
            assert_eq!(there, corner.x() + 31.0 * by, "{case}");
        }
        fixture.button(BTN_LEFT, false);
        assert_only_on(&mut fixture, window, Some(side));
        fixture.pointer_by(1.0, 0.0);
        let on = fixture.state().pointer_output();
        assert_eq!(on, Some(side), "{case}: it goes on from there");
    }
}

/// Without a lit monitor a window the policy places does not go to the shared output instead.
#[test]
fn a_place_on_a_dark_monitor_stays_there() {
    use koke_policy::contract::{self, Command};
    use koke_policy::session::PROTOCOL_VERSION;

    let mut fixture = Fixture::new().expect("a fixture");
    let (_app, window) = window_at(&mut fixture, 100.0, 100.0);
    let monitor = fixture.output_id();
    let (_, _made) = come(&mut fixture);
    let state = fixture.state_mut();
    assert!(state.outputs.set_powered(monitor, false));
    let place = Command::Place {
        id: policy_window(window),
        rect: contract::Rect {
            x: 50.0,
            y: 60.0,
            width: 64.0,
            height: 48.0,
        },
        transition: None,
    };
    state.apply_commands(vec![place], PROTOCOL_VERSION);

    assert_eq!(rect_of(&fixture, window).origin(), Point::new(50.0, 60.0));
    assert_only_on(&mut fixture, window, Some(monitor));
}

pub(super) fn point_at(fixture: &mut Fixture, output: OutputId, x: f64, y: f64) {
    fixture.inject(InputEvent::PointerMotionAbsolute {
        output,
        at: Point::new(x, y),
        time_us: 1,
    });
}

/// The virtual output goes while the user moves a window there, and another comes in its place:
/// the window is on a monitor, or waits for one, however little the pointer moves then.
#[test]
fn a_window_moved_over_a_virtual_output_that_went_goes_to_no_later_one() {
    for unplugged in [false, true] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (_app, _toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        let monitor = fixture.output_id();
        let frame = fixture.state().output_frame(monitor).expect("a frame");
        let (first, made) = come(&mut fixture);
        point_at(&mut fixture, monitor, 110.0, 110.0);
        fixture.button(BTN_LEFT, true);
        let state = fixture.state_mut();
        assert!(state.begin_interactive(window, Interaction::Move, BTN_LEFT));
        point_at(&mut fixture, made, 300.0, 200.0);
        assert_only_on(&mut fixture, window, Some(made));
        let shared = area(&fixture, made);
        if unplugged {
            assert!(fixture.state_mut().remove_output(monitor));
            fixture.follow_virtual_outputs();
        }
        go(&mut fixture, first);
        let (_, next) = come(&mut fixture);
        assert_eq!(area(&fixture, next), shared, "it lies where the first did");
        let on = (!unplugged).then_some(monitor);

        assert_only_on(&mut fixture, window, on);
        fixture.pointer_by(3.0, 2.0);
        assert_only_on(&mut fixture, window, on);
        fixture.button(BTN_LEFT, false);
        assert_only_on(&mut fixture, window, on);
        if unplugged {
            let back = fixture.plug_output("fixture-2", frame, HeadId(7));
            assert_only_on(&mut fixture, window, Some(back));
        }
    }
}

/// A resize of a window whose virtual output went goes on from where the window is now, not from
/// how far away that is.
#[test]
fn a_resize_goes_on_where_its_window_went() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
    grow(&mut fixture, (&mut app, toplevel), 400, 300);
    let monitor = fixture.output_id();
    let (of, made) = come(&mut fixture);
    bind_outputs(&mut fixture, &mut app);
    send(&mut fixture, window);
    let there = area(&fixture, made).origin();
    let corner = rect_of(&fixture, window);
    let (x, y) = (corner.right() - there.x(), corner.bottom() - there.y());
    point_at(&mut fixture, made, x - 5.0, y - 5.0);
    fixture.button(BTN_LEFT, true);
    let edges = ResizeEdges {
        right: true,
        bottom: true,
        ..ResizeEdges::default()
    };
    let state = fixture.state_mut();
    assert!(state.begin_interactive(window, Interaction::Resize(edges), BTN_LEFT));

    go(&mut fixture, of);
    fixture.pointer_by(10.0, 20.0);
    fixture.button(BTN_LEFT, false);
    take_size(&mut fixture, &mut app, toplevel);

    assert_only_on(&mut fixture, window, Some(monitor));
    let size = rect_of(&fixture, window).size();
    assert_eq!((size.w(), size.h()), (410.0, 320.0));
}

/// The share ends without a monitor, and one comes elsewhere before the client takes the size it
/// was asked for there: the window is where that monitor shows it.
#[test]
fn a_size_taken_late_is_where_the_next_monitor_is() {
    for answers in [true, false] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        let monitor = fixture.output_id();
        let (of, _) = come(&mut fixture);
        send(&mut fixture, window);
        assert!(fixture.state_mut().remove_output(monitor));
        fixture.follow_virtual_outputs();
        let state = fixture.state_mut();
        state.resize_window(window, (400.0, 300.0)).expect("asked");
        go(&mut fixture, of);
        let mode = Size::new(1920, 1080).expect("a size");
        let left = Point::new(-1920, 0);
        let frame = OutputFrame::new(left, mode, Scale120::ONE, Transform::Normal);
        let next = fixture.plug_output("fixture-2", frame.expect("a frame"), HeadId(7));
        bind_outputs(&mut fixture, &mut app);
        assert_only_on(&mut fixture, window, Some(next));
        let waits = rect_of(&fixture, window);

        settle(&mut fixture, answers.then_some((&mut app, toplevel)));

        assert_only_on(&mut fixture, window, Some(next));
        let rect = rect_of(&fixture, window);
        assert_eq!(rect.origin(), waits.origin(), "{answers}: it stays there");
        assert_eq!(rect.width() == 400.0, answers, "{rect:?}");
    }
}

/// The user takes hold of `window`, on output `on`, near its corner, to move it.
pub(super) fn take_hold(fixture: &mut Fixture, window: WindowId, on: OutputId) {
    take_hold_to(fixture, window, on, Interaction::Move);
}

fn take_hold_to(fixture: &mut Fixture, window: WindowId, on: OutputId, how: Interaction) {
    let (corner, from) = (
        rect_of(fixture, window).origin(),
        area(fixture, on).origin(),
    );
    let (x, y) = (corner.x() - from.x(), corner.y() - from.y());
    point_at(fixture, on, x + 10.0, y + 10.0);
    fixture.button(BTN_LEFT, true);
    let state = fixture.state_mut();
    assert!(state.begin_interactive(window, how, BTN_LEFT));
}

pub(super) fn set_mode(fixture: &mut Fixture, window: WindowId, mode: WindowMode) {
    let op = Effect::Wm(WmOp::SetMode(window, mode));
    fixture.state_mut().apply_effect(op);
}

/// What a window that the user moves has yet to take a size for.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Asked {
    Resize,
    /// The user resized it, and let go.
    ResizeByHand,
    /// Its maximize ended before the user took hold of it.
    Restore,
    /// Its maximize ended, not by the move, as the user had hold of it already.
    RestoreInHand,
}

/// The client takes the size it was asked for only once the user has the window elsewhere, or not
/// in time: the window is where the user has it, among monitors alone too, held still or let go,
/// and goes back there from its next maximize.
#[test]
fn a_size_taken_late_leaves_a_window_where_the_user_took_it() {
    let asks = [
        Asked::Resize,
        Asked::ResizeByHand,
        Asked::Restore,
        Asked::RestoreInHand,
    ];
    let ways = [(true, false), (false, true), (false, false)];
    let cases = asks.into_iter().flat_map(|asked| {
        let held = [false, true].into_iter();
        let held = held.filter(move |held| !held || asked != Asked::RestoreInHand);
        held.flat_map(move |held| ways.map(|way| (asked, held, way)))
    });
    for ((asked, held, (from, to)), answers) in cases.flat_map(|case| [(case, true), (case, false)])
    {
        let case = format!("{asked:?}, held: {held}, {from} to {to}, answers: {answers}");
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        let monitor = fixture.output_id();
        let (_, made) = come(&mut fixture);
        bind_outputs(&mut fixture, &mut app);
        let side = |shared| if shared { made } else { monitor };
        if from {
            send(&mut fixture, window);
        }
        if asked == Asked::Resize {
            let state = fixture.state_mut();
            state.resize_window(window, (200.0, 150.0)).expect("asked");
        } else if asked == Asked::ResizeByHand {
            let edges = ResizeEdges {
                right: true,
                bottom: true,
                ..ResizeEdges::default()
            };
            take_hold_to(&mut fixture, window, side(from), Interaction::Resize(edges));
            fixture.pointer_by(136.0, 102.0);
            fixture.button(BTN_LEFT, false);
        } else {
            set_mode(&mut fixture, window, WindowMode::Maximized);
            take_size(&mut fixture, &mut app, toplevel);
        }
        if asked == Asked::Restore {
            set_mode(&mut fixture, window, WindowMode::Normal);
        }
        take_hold(&mut fixture, window, side(from));
        if asked == Asked::RestoreInHand {
            set_mode(&mut fixture, window, WindowMode::Normal);
        }
        point_at(&mut fixture, side(to), 400.0, 300.0);
        if !held {
            fixture.button(BTN_LEFT, false);
        }
        let there = rect_of(&fixture, window).origin();
        let corner = area(&fixture, side(to)).origin();
        assert_eq!(there, Point::new(corner.x() + 390.0, corner.y() + 290.0));

        settle(&mut fixture, answers.then_some((&mut app, toplevel)));

        assert_eq!(rect_of(&fixture, window).origin(), there, "{case}");
        assert_only_on(&mut fixture, window, Some(side(to)));
        let resized = matches!(asked, Asked::Resize | Asked::ResizeByHand);
        let size = if resized { 200.0 } else { 64.0 };
        let width = rect_of(&fixture, window).width();
        assert_eq!(width == size, answers, "{case}: {width}");
        if held {
            fixture.pointer_by(5.0, 7.0);
            let on = Point::new(there.x() + 5.0, there.y() + 7.0);
            assert_eq!(rect_of(&fixture, window).origin(), on, "{case}: it goes on");
            fixture.button(BTN_LEFT, false);
            continue;
        }
        for mode in [WindowMode::Maximized, WindowMode::Normal] {
            set_mode(&mut fixture, window, mode);
            take_size(&mut fixture, &mut app, toplevel);
        }
        assert_eq!(rect_of(&fixture, window).origin(), there, "{case}: back");
        assert_only_on(&mut fixture, window, Some(side(to)));
    }
}

/// A maximized window that the user takes to the other side, and lets go before its client has
/// taken the size it goes back to, is there.
#[test]
fn a_maximized_window_let_go_on_the_other_side_is_there() {
    for (from, stops) in [(true, false), (true, true), (false, false), (false, true)] {
        for answers in [true, false] {
            let mut fixture = Fixture::new().expect("a fixture");
            let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
            let monitor = fixture.output_id();
            let (_, made) = come(&mut fixture);
            bind_outputs(&mut fixture, &mut app);
            let (here, there) = if from {
                send(&mut fixture, window);
                (made, monitor)
            } else {
                (monitor, made)
            };
            set_mode(&mut fixture, window, WindowMode::Maximized);
            take_size(&mut fixture, &mut app, toplevel);
            take_hold(&mut fixture, window, here);
            if stops {
                // It leaves its maximize on the side it is on.
                point_at(&mut fixture, here, 200.0, 200.0);
            }
            point_at(&mut fixture, there, 400.0, 300.0);
            fixture.button(BTN_LEFT, false);

            settle(&mut fixture, answers.then_some((&mut app, toplevel)));

            assert_only_on(&mut fixture, window, Some(there));
            let shown = rect_of(&fixture, window);
            assert!(shown.contains_point(fixture.state().pointer_location()));
        }
    }
}

/// How the outputs change while a window is on its way to one.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Change {
    ItsMonitorGoes,
    NoMonitorStays,
    /// Each goes, and comes again where it was, as those do that a rollback drives anew.
    MonitorsAreMadeAnew,
    MonitorComes,
    ShareComes,
}

/// A maximized window that is sent to the other side, or placed there by the policy, gets there
/// however the outputs change before its client takes the size: it does not stay in a share.
#[test]
fn a_maximized_window_on_its_way_gets_there_as_the_outputs_change() {
    let back = [
        Change::ItsMonitorGoes,
        Change::NoMonitorStays,
        Change::MonitorsAreMadeAnew,
        Change::MonitorComes,
        Change::ShareComes,
    ];
    let sent = back.map(|change| (true, false, change));
    let placed = back.map(|change| (true, true, change));
    let there = [
        Change::MonitorsAreMadeAnew,
        Change::MonitorComes,
        Change::ShareComes,
    ];
    let there = there.map(|change| (false, false, change));
    let cases = sent.into_iter().chain(placed).chain(there);
    for ((back, places, change), answers) in cases.flat_map(|case| [(case, true), (case, false)]) {
        let case = format!("back: {back}, placed: {places}, {change:?}, answers: {answers}");
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        let mut monitors = fixture.output_ids();
        let (_, made) = come(&mut fixture);
        bind_outputs(&mut fixture, &mut app);
        if back {
            send(&mut fixture, window);
        }
        set_mode(&mut fixture, window, WindowMode::Maximized);
        take_size(&mut fixture, &mut app, toplevel);
        if places {
            let size = Size::new(220.0, 160.0).expect("a size");
            let to = Rect::new(Point::new(300.0, 50.0), size).expect("a rect");
            let place = Effect::Wm(WmOp::Place(window, to));
            fixture.state_mut().apply_batch(vec![place]);
        } else if back {
            let state = fixture.state_mut();
            let name = state.outputs.get(monitors[0]).expect("one").output.name();
            state.send_window(window, None, Some(&name)).expect("sent");
        } else {
            send(&mut fixture, window);
        }

        match change {
            Change::ItsMonitorGoes => assert!(fixture.state_mut().remove_output(monitors[0])),
            Change::NoMonitorStays => {
                for &monitor in &monitors {
                    assert!(fixture.state_mut().remove_output(monitor));
                }
            }
            Change::MonitorsAreMadeAnew => {
                let was = monitors.clone().into_iter().map(|monitor| {
                    let state = fixture.state_mut();
                    let frame = state.output_frame(monitor).expect("a frame");
                    let name = state.outputs.get(monitor).expect("one").output.name();
                    assert!(state.remove_output(monitor));
                    (name, frame)
                });
                let was: Vec<_> = was.collect();
                fixture.follow_virtual_outputs();
                let heads = [HeadId(7), HeadId(8)];
                let anew = was.into_iter().zip(heads);
                let anew =
                    anew.map(|((name, frame), head)| fixture.plug_output(&name, frame, head));
                monitors = anew.collect();
            }
            Change::MonitorComes => {
                let mode = Size::new(1920, 1080).expect("a size");
                let frame =
                    OutputFrame::new(Point::new(2560, 0), mode, Scale120::ONE, Transform::Normal);
                fixture.plug_output("fixture-3", frame.expect("a frame"), HeadId(7));
            }
            Change::ShareComes => {
                come(&mut fixture);
            }
        }
        fixture.follow_virtual_outputs();
        bind_outputs(&mut fixture, &mut app);
        settle(&mut fixture, answers.then_some((&mut app, toplevel)));

        let there = match change {
            _ if !back => Some(made),
            Change::NoMonitorStays => None,
            Change::ItsMonitorGoes => Some(monitors[1]),
            Change::MonitorsAreMadeAnew | Change::MonitorComes | Change::ShareComes => {
                Some(monitors[0])
            }
        };
        let shown = drawn_on(&mut fixture, made).contains(&window);
        assert_eq!(shown, !back, "{case}: in the share");
        assert_only_on(&mut fixture, window, there);
        if let Some(there) = there {
            let (rect, whole) = (rect_of(&fixture, window), area(&fixture, there));
            assert_eq!(rect.origin(), whole.origin(), "{case}");
            assert_eq!(rect.size() == whole.size(), answers, "{case}: {rect:?}");
        }
    }
}

/// Where one batch takes a window.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Way {
    FromTheShare,
    /// There is no monitor.
    FromTheShareToWait,
    ToTheShare,
    ToAnotherMonitor,
}

/// One batch puts a window on another side, or another monitor, and changes its size mode: the
/// mode is that of a window which is there already. It fills an output there, whenever its client
/// answers, and goes back from it to where the batch put it, unless it had a mode before.
#[test]
fn a_window_taken_over_and_given_a_size_mode_in_one_batch_is_there() {
    use WindowMode::{Fullscreen, Maximized, Normal};
    let ways = [
        Way::FromTheShare,
        Way::FromTheShareToWait,
        Way::ToTheShare,
        Way::ToAnotherMonitor,
    ];
    // Whether it has a place of its own to go back to.
    let starts = [
        (Normal, true),
        (Maximized, true),
        (Fullscreen, true),
        (Fullscreen, false),
    ];
    let cases = ways.into_iter().flat_map(|way| {
        let starts = starts.into_iter();
        starts.flat_map(move |start| [Normal, Maximized, Fullscreen].map(|end| (way, start, end)))
    });
    for ((way, (start, own), end), answers) in cases.flat_map(|case| [(case, true), (case, false)])
    {
        let case = format!("{way:?}, {start:?} (own: {own}) to {end:?}, answers: {answers}");
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        let monitors = fixture.output_ids();
        let (_, made) = come(&mut fixture);
        bind_outputs(&mut fixture, &mut app);
        if matches!(way, Way::FromTheShare | Way::FromTheShareToWait) {
            send(&mut fixture, window);
        }
        if start != Normal {
            set_mode(&mut fixture, window, start);
            take_size(&mut fixture, &mut app, toplevel);
        }
        if !own {
            let nothing = Size::new(0.0, 0.0).expect("no size");
            let place = Rect::new(rect_of(&fixture, window).origin(), nothing);
            let windows = &mut fixture.state_mut().windows;
            windows.forget_restore(window);
            windows.remember_restore(window, place.expect("a rect"));
        }
        let was = area(&fixture, monitors[1]);
        let (mut to, desk) = match way {
            Way::FromTheShareToWait => {
                for &monitor in &monitors {
                    assert!(fixture.state_mut().remove_output(monitor));
                }
                fixture.follow_virtual_outputs();
                (None, Desk::Monitors)
            }
            Way::ToTheShare => (Some(made), Desk::Virtual(made)),
            Way::FromTheShare | Way::ToAnotherMonitor => (Some(monitors[1]), Desk::Monitors),
        };
        let corner = to.map_or(was, |to| area(&fixture, to)).origin();
        let size = Size::new(220.0, 160.0).expect("a size");
        let place = Rect::new(Point::new(corner.x() + 60.0, corner.y() + 40.0), size);
        let place = place.expect("a rect");
        // Between monitors it goes back from the mode it had to the place it has remembered since.
        let remembers = start != Normal && (own || end == Maximized);
        let first = (way == Way::ToAnotherMonitor && remembers).then_some(monitors[0]);
        if end == Normal {
            to = first.or(to);
        }
        let had = rect_of(&fixture, window).size();

        let ops = [
            WmOp::PlaceOn(window, place, desk),
            WmOp::SetMode(window, end),
        ];
        let state = fixture.state_mut();
        state.apply_batch(ops.map(Effect::Wm).into());
        settle(&mut fixture, answers.then_some((&mut app, toplevel)));
        if first.is_some() && end == Normal && !answers {
            // It is there at the size it had, which reaches over both monitors.
            take_size(&mut fixture, &mut app, toplevel);
        }

        let shown = drawn_on(&mut fixture, made).contains(&window);
        assert_eq!(shown, way == Way::ToTheShare, "{case}: in the share");
        assert_only_on(&mut fixture, window, to);
        if to.is_none() {
            let mode = Size::new(1920, 1080).expect("a size");
            let frame = OutputFrame::new(Point::new(0, 0), mode, Scale120::ONE, Transform::Normal);
            let next = fixture.plug_output("fixture-3", frame.expect("a frame"), HeadId(7));
            fixture.follow_virtual_outputs();
            to = Some(next);
            assert_only_on(&mut fixture, window, to);
        } else if let Some(to) = to.filter(|_| end != Normal) {
            let (rect, whole) = (rect_of(&fixture, window), area(&fixture, to));
            assert_eq!(rect.origin(), whole.origin(), "{case}");
            let fills = answers || had == whole.size();
            assert_eq!(rect.size() == whole.size(), fills, "{case}: {rect:?}");
        }
        while fixture.state().windows().mode(window) != Some(Normal) {
            set_mode(&mut fixture, window, Normal);
            take_size(&mut fixture, &mut app, toplevel);
        }
        assert_only_on(&mut fixture, window, first.or(to));
        if start == Normal && way != Way::FromTheShareToWait && (answers || end != Normal) {
            assert_eq!(rect_of(&fixture, window), place, "{case}: back");
        }
    }
}

/// A window that leaves a mode and takes one in one batch takes it where it was to go back to:
/// without a size of its own, on its monitor.
#[test]
fn a_window_that_changes_its_mode_twice_at_once_is_where_it_was_to_go_back_to() {
    let ends = [WindowMode::Maximized, WindowMode::Fullscreen];
    for (end, own) in ends.into_iter().flat_map(|end| [(end, false), (end, true)]) {
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 1500.0, 100.0);
        let [first, on] = fixture.output_ids()[..] else {
            panic!("two monitors");
        };
        assert_only_on(&mut fixture, window, Some(on));
        let (at, side) = if own {
            (Point::new(100.0, 100.0), 200.0)
        } else {
            (rect_of(&fixture, window).origin(), 0.0)
        };
        let place = Rect::new(at, Size::new(side, side).expect("a size"));
        let windows = &mut fixture.state_mut().windows;
        windows.remember_restore(window, place.expect("a rect"));
        set_mode(&mut fixture, window, WindowMode::Maximized);
        take_size(&mut fixture, &mut app, toplevel);

        let modes = [WindowMode::Normal, end].map(|mode| Effect::Wm(WmOp::SetMode(window, mode)));
        fixture.state_mut().apply_batch(modes.into());
        take_size(&mut fixture, &mut app, toplevel);

        let there = if own { first } else { on };
        assert_only_on(&mut fixture, window, Some(there));
        let (rect, whole) = (rect_of(&fixture, window), area(&fixture, there));
        assert_eq!(rect, whole, "{end:?}, own: {own}");
    }
}

/// The last monitor goes while a window is on its way to a virtual output: that is where the window
/// is once its client answered, and it does not leave as the monitor comes back.
#[test]
fn a_window_sent_as_the_last_monitor_goes_does_not_leave_as_it_comes_back() {
    for answers in [true, false] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        let monitor = fixture.output_id();
        let frame = fixture.state().output_frame(monitor).expect("a frame");
        let (_, made) = come(&mut fixture);
        bind_outputs(&mut fixture, &mut app);
        set_mode(&mut fixture, window, WindowMode::Maximized);
        take_size(&mut fixture, &mut app, toplevel);
        send(&mut fixture, window);
        assert!(fixture.state_mut().remove_output(monitor));
        fixture.follow_virtual_outputs();
        settle(&mut fixture, answers.then_some((&mut app, toplevel)));
        assert_only_on(&mut fixture, window, Some(made));

        fixture.plug_output("fixture-1", frame, HeadId(7));
        fixture.follow_virtual_outputs();

        let bound_for = fixture.state().desk_bound_for(window);
        assert_eq!(bound_for, Desk::Virtual(made), "answers: {answers}");
        if !answers {
            take_size(&mut fixture, &mut app, toplevel);
        }
        assert_only_on(&mut fixture, window, Some(made));
    }
}

/// What is decided after the user moved a window that waits for its size is not undone by the
/// move: a snap at the drop, or a place of the policy's.
#[test]
fn what_is_decided_after_a_move_wins_over_it() {
    for (snaps, answers) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        let monitor = fixture.output_id();
        come(&mut fixture);
        bind_outputs(&mut fixture, &mut app);
        send(&mut fixture, window);
        let state = fixture.state_mut();
        state.resize_window(window, (200.0, 150.0)).expect("asked");
        let on = fixture.state().windows().output_of(window).expect("one");
        take_hold(&mut fixture, window, on);
        point_at(&mut fixture, monitor, 400.0, 300.0);
        let to = if snaps {
            point_at(&mut fixture, monitor, 400.0, 1.0);
            fixture.button(BTN_LEFT, false);
            assert_eq!(
                fixture.state().windows().mode(window),
                Some(WindowMode::Maximized)
            );
            area(&fixture, monitor)
        } else {
            fixture.button(BTN_LEFT, false);
            let size = Size::new(220.0, 160.0).expect("a size");
            let to = Rect::new(Point::new(300.0, 50.0), size).expect("a rect");
            let place = Effect::Wm(WmOp::Place(window, to));
            fixture.state_mut().apply_batch(vec![place]);
            to
        };

        settle(&mut fixture, answers.then_some((&mut app, toplevel)));

        assert_only_on(&mut fixture, window, Some(monitor));
        let rect = rect_of(&fixture, window);
        assert_eq!(rect.origin(), to.origin(), "snaps: {snaps}, {answers}");
        assert_eq!(rect.size() == to.size(), answers, "{rect:?}");
    }
}

/// The same of a maximized window, which has yet to go back to its own size in the user's hand: the
/// policy's place is where it is once let go.
#[test]
fn a_place_after_a_maximize_was_left_wins_over_the_pointer() {
    for answers in [true, false] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        let monitor = fixture.output_id();
        let (_, made) = come(&mut fixture);
        bind_outputs(&mut fixture, &mut app);
        set_mode(&mut fixture, window, WindowMode::Maximized);
        take_size(&mut fixture, &mut app, toplevel);
        take_hold(&mut fixture, window, monitor);
        point_at(&mut fixture, made, 400.0, 300.0);
        let size = rect_of(&fixture, window).size();
        let to = Rect::new(Point::new(300.0, 50.0), size).expect("a rect");
        let place = Effect::Wm(WmOp::Place(window, to));
        fixture.state_mut().apply_batch(vec![place]);
        fixture.button(BTN_LEFT, false);

        settle(&mut fixture, answers.then_some((&mut app, toplevel)));

        assert_only_on(&mut fixture, window, Some(monitor));
        assert_eq!(rect_of(&fixture, window).origin(), to.origin());
    }
}

/// The share a maximized window was dragged onto ends before the client took the size it goes back
/// to: the window comes to the pointer as that moves on.
#[test]
fn a_maximized_window_dragged_onto_a_share_that_ends_stays_in_hand() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
    let monitor = fixture.output_id();
    let (of, made) = come(&mut fixture);
    bind_outputs(&mut fixture, &mut app);
    set_mode(&mut fixture, window, WindowMode::Maximized);
    take_size(&mut fixture, &mut app, toplevel);
    take_hold(&mut fixture, window, monitor);
    point_at(&mut fixture, made, 400.0, 300.0);
    go(&mut fixture, of);
    point_at(&mut fixture, monitor, 500.0, 300.0);
    take_size(&mut fixture, &mut app, toplevel);

    fixture.pointer_by(20.0, 30.0);

    let at = fixture.state().pointer_location();
    assert_eq!(at, Point::new(520.0, 330.0));
    let rect = rect_of(&fixture, window);
    assert!(rect.contains_point(at), "{rect:?}");
    fixture.button(BTN_LEFT, false);
    assert_only_on(&mut fixture, window, Some(monitor));
}

/// A window at its own size waits for its client too, where a send changes its size (it leaves
/// a snap) or the client has yet to take an earlier one: it goes there then, or stays if the
/// output went meanwhile.
#[test]
fn a_send_waits_for_the_size_of_a_window_that_has_yet_to_take_one() {
    for snapped in [true, false] {
        for (answers, goes) in [(true, false), (false, false), (true, true)] {
            let case = format!("snapped: {snapped}, answers: {answers}, goes: {goes}");
            let mut fixture = Fixture::new().expect("a fixture");
            let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
            let monitor = fixture.output_id();
            let own = rect_of(&fixture, window);
            if snapped {
                let all = area(&fixture, monitor);
                let half = Size::new(all.width() / 2.0, all.height()).expect("a size");
                let half = Rect::new(all.origin(), half).expect("a rect");
                let mut batch = Batch::default();
                let state = fixture.state_mut();
                state.snap_to(window, half, (monitor, all), own, &mut batch);
                state.commit_batch(batch);
                take_size(&mut fixture, &mut app, toplevel);
                assert_eq!(rect_of(&fixture, window), half);
            } else {
                let state = fixture.state_mut();
                state.resize_window(window, (400.0, 300.0)).expect("asked");
            }
            let before = rect_of(&fixture, window);
            let (of, made) = come(&mut fixture);
            bind_outputs(&mut fixture, &mut app);

            send(&mut fixture, window);
            assert_eq!(rect_of(&fixture, window), before, "{case}: it waits");
            if !goes {
                go(&mut fixture, of);
            }
            settle(&mut fixture, answers.then_some((&mut app, toplevel)));

            let on = if goes { made } else { monitor };
            assert_only_on(&mut fixture, window, Some(on));
            let rect = rect_of(&fixture, window);
            assert!(holds(area(&fixture, on), rect), "{case}: {rect:?}");
            if !goes {
                assert_eq!(rect.origin(), before.origin(), "{case}: it never left");
            }
        }
    }
}

/// A monitor just came over a virtual output, which is yet to make way: what the user points at,
/// presses on and takes along there is on the monitor.
#[test]
fn a_monitor_that_came_over_a_virtual_output_keeps_what_is_taken_there() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (_one, _, window) = drawn_window(&mut fixture, 100.0, 100.0);
    let (_two, shared) = window_at(&mut fixture, 400.0, 100.0);
    let first = fixture.output_id();
    let (_, made) = come(&mut fixture);
    send(&mut fixture, shared);
    let corner = area(&fixture, made).origin();
    let frame = OutputFrame::new(
        Point::new(corner.x() as i32 - 100, 0),
        Size::new(2560, 1440).expect("a size"),
        Scale120::ONE,
        Transform::Normal,
    );
    let wide = fixture.plug_output("fixture-2", frame.expect("a frame"), HeadId(7));
    let over = rect_of(&fixture, shared);
    assert!(holds(area(&fixture, wide), over), "{over:?}");
    let on_it = (
        over.left() - area(&fixture, wide).left() + 10.0,
        over.top() + 10.0,
    );

    let on = |fixture: &Fixture| {
        let state = fixture.state();
        let nothing = state.hit(state.pointer_location()).is_none();
        (
            state.shows_pointer(wide),
            state.shows_pointer(made),
            nothing,
        )
    };
    point_at(&mut fixture, wide, on_it.0, on_it.1);
    assert_eq!(on(&fixture), (true, false, true));
    fixture.pointer_by(5.0, 5.0);
    assert_eq!(on(&fixture), (true, false, true));

    point_at(&mut fixture, first, 110.0, 110.0);
    fixture.button(BTN_LEFT, true);
    let state = fixture.state_mut();
    assert!(state.begin_interactive(window, Interaction::Move, BTN_LEFT));
    point_at(&mut fixture, wide, on_it.0, on_it.1);
    fixture.button(BTN_LEFT, false);
    assert_only_on(&mut fixture, window, Some(wide));
    fixture.follow_virtual_outputs();
    assert_only_on(&mut fixture, window, Some(wide));
    assert_only_on(&mut fixture, shared, Some(made));
}
