// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows that come back: where they were, as they were, after the application's restart
//! and after kokeWM's.

use koke_geom::Point;

use super::{
    App, Win, apply, connect_sandboxed, ended, frame_of, place, rect, right_of_the_first, started,
    state_dir, take_size,
};
use crate::app::arrange::Batch;
use crate::app::policy::bridge::Effect;
use crate::app::virtual_outputs;
use crate::config::{Config, SessionConfig};
use crate::input::OutputId;
use crate::output::configure::HeadId;
use crate::testkit::client::{SessionReason, ToplevelConfigure};
use crate::testkit::fixture::{Fixture, OutputSpec};
use crate::wm::ops::{TiledEdges, WindowMode, WmOp};

const RESTORE: SessionReason = SessionReason::SessionRestore;

/// Runs an application whose window `w` `leave` leaves as it wants, and starts it again for
/// `reason`: the second run, and its window.
fn again_after(
    fixture: &mut Fixture,
    reason: SessionReason,
    leave: impl FnOnce(&mut Fixture, &mut App, &Win),
) -> (App, Win) {
    let mut app = App::new(fixture);
    let win = app.open(fixture, "w");
    leave(fixture, &mut app, &win);
    let id = app.quit(fixture);
    let mut app = App::again(fixture, reason, &id);
    let win = app.reopen(fixture, "w");
    assert!(app.is_window_restored(&win));
    (app, win)
}

fn mode(fixture: &Fixture, win: &Win) -> WindowMode {
    fixture.state().windows().mode(win.id).expect("a window")
}

fn configure(size: (i32, i32)) -> ToplevelConfigure {
    ToplevelConfigure {
        size,
        ..ToplevelConfigure::default()
    }
}

#[test]
fn a_window_comes_back_where_it_was() {
    let mut fixture = Fixture::new().expect("a fixture");
    let was = rect(200.0, 150.0, 500.0, 300.0);
    for reason in [SessionReason::Launch, SessionReason::Recover, RESTORE] {
        let (app, win) = again_after(&mut fixture, reason, |fixture, app, win| {
            place(fixture, app, win, was);
        });
        assert_eq!(app.first_configure(&win), configure((500, 300)));
        assert_eq!(frame_of(&fixture, &win), was);
        assert_eq!(fixture.state().windows().focus(), Some(win.id));
        app.quit(&mut fixture);
    }
}

#[test]
fn a_window_comes_back_after_kokewms_restart() {
    let state = state_dir();
    let was = [
        rect(200.0, 150.0, 500.0, 300.0),
        rect(10.0, 20.0, 400.0, 350.0),
    ];
    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::new(&mut fixture);
    for (name, was) in ["a", "b"].into_iter().zip(was) {
        let win = app.open(&mut fixture, name);
        place(&mut fixture, &mut app, &win, was);
    }
    let id = app.id.clone();
    ended(fixture, vec![app]);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::again(&mut fixture, RESTORE, &id);
    assert!(app.is_restored());
    for (name, was) in ["a", "b"].into_iter().zip(was) {
        let win = app.reopen(&mut fixture, name);
        assert!(app.is_window_restored(&win), "{name}");
        assert_eq!(frame_of(&fixture, &win), was, "{name}");
    }
}

#[test]
fn a_maximized_window_goes_back_to_its_size() {
    let mut fixture = Fixture::new().expect("a fixture");
    let own = rect(200.0, 150.0, 500.0, 300.0);
    let (mut app, win) = again_after(&mut fixture, RESTORE, |fixture, app, win| {
        place(fixture, app, win, own);
        apply(
            fixture,
            app,
            win,
            WmOp::SetMode(win.id, WindowMode::Maximized),
        );
    });
    let maximized = ToplevelConfigure {
        maximized: true,
        ..configure((1280, 800))
    };
    assert_eq!(app.first_configure(&win), maximized);
    assert_eq!(frame_of(&fixture, &win), rect(0.0, 0.0, 1280.0, 800.0));
    let normal = WmOp::SetMode(win.id, WindowMode::Normal);
    apply(&mut fixture, &mut app, &win, normal);
    assert_eq!(frame_of(&fixture, &win), own);
}

#[test]
fn a_fullscreen_window_goes_back_to_maximized() {
    let mut fixture = Fixture::new().expect("a fixture");
    let own = rect(200.0, 150.0, 500.0, 300.0);
    let (mut app, win) = again_after(&mut fixture, RESTORE, |fixture, app, win| {
        place(fixture, app, win, own);
        for mode in [WindowMode::Maximized, WindowMode::Fullscreen] {
            apply(fixture, app, win, WmOp::SetMode(win.id, mode));
        }
    });
    let first = app.first_configure(&win);
    assert!(first.fullscreen && !first.maximized);
    for back in [WindowMode::Maximized, WindowMode::Normal] {
        let normal = WmOp::SetMode(win.id, WindowMode::Normal);
        apply(&mut fixture, &mut app, &win, normal);
        assert_eq!(mode(&fixture, &win), back);
    }
    assert_eq!(frame_of(&fixture, &win), own);
}

#[test]
fn a_minimized_window_stays_minimized_but_for_a_new_launch() {
    let mut fixture = Fixture::new().expect("a fixture");
    for (reason, minimized) in [
        (RESTORE, true),
        (SessionReason::Recover, true),
        (SessionReason::Launch, false),
    ] {
        let (app, win) = again_after(&mut fixture, reason, |fixture, app, win| {
            apply(fixture, app, win, WmOp::SetMinimized(win.id, true));
        });
        let windows = fixture.state().windows();
        assert_eq!(windows.is_minimized(win.id), minimized, "{reason:?}");
        assert_eq!(windows.focus(), (!minimized).then_some(win.id));
        app.quit(&mut fixture);
    }
}

/// The next run of an application that hangs takes its session over, with all there is of it.
#[test]
fn a_hung_applications_window_is_as_it_was_in_its_next_run() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut hung = App::new(&mut fixture);
    let win = hung.open(&mut fixture, "w");
    apply(
        &mut fixture,
        &mut hung,
        &win,
        WmOp::SetMinimized(win.id, true),
    );
    let mut app = App::again(&mut fixture, SessionReason::Recover, &hung.id);
    let win = app.reopen(&mut fixture, "w");
    assert!(app.is_window_restored(&win));
    assert!(fixture.state().windows().is_minimized(win.id));
}

/// The policy takes a maximized window to a half of the output: it unmaximizes it and places
/// it there in one batch. It is there that it comes back, not where it was before.
#[test]
fn a_window_unmaximized_to_another_place_comes_back_to_that_one() {
    let mut fixture = Fixture::new().expect("a fixture");
    let half = rect(0.0, 0.0, 640.0, 800.0);
    let (_app, win) = again_after(&mut fixture, RESTORE, |fixture, app, win| {
        place(fixture, app, win, rect(200.0, 150.0, 500.0, 300.0));
        let maximized = WmOp::SetMode(win.id, WindowMode::Maximized);
        apply(fixture, app, win, maximized);
        let normal = WmOp::SetMode(win.id, WindowMode::Normal);
        let there = [normal, WmOp::Place(win.id, half)].map(Effect::Wm);
        fixture.state_mut().apply_batch(there.into());
        app.roundtrip(fixture);
        take_size(&mut app.client, win.toplevel);
        app.roundtrip(fixture);
        assert_eq!(frame_of(fixture, win), half);
    });
    assert_eq!(frame_of(&fixture, &win), half);
}

/// A window that is on its way back from a size mode as its application ends was at its own
/// place already, as far as the user goes.
#[test]
fn a_window_that_ends_as_it_unmaximizes_comes_back_to_its_own_place() {
    let mut fixture = Fixture::new().expect("a fixture");
    let own = rect(200.0, 150.0, 500.0, 300.0);
    let (_app, win) = again_after(&mut fixture, RESTORE, |fixture, app, win| {
        place(fixture, app, win, own);
        let maximized = WmOp::SetMode(win.id, WindowMode::Maximized);
        apply(fixture, app, win, maximized);
        let normal = WmOp::SetMode(win.id, WindowMode::Normal);
        fixture.state_mut().apply_effect(Effect::Wm(normal));
    });
    assert_eq!(mode(&fixture, &win), WindowMode::Normal);
    assert_eq!(frame_of(&fixture, &win), own);
}

#[test]
fn a_snapped_window_goes_back_from_its_snap() {
    let mut fixture = Fixture::new().expect("a fixture");
    let own = rect(200.0, 150.0, 500.0, 300.0);
    let half = rect(0.0, 0.0, 640.0, 800.0);
    let (_app, win) = again_after(&mut fixture, RESTORE, |fixture, app, win| {
        place(fixture, app, win, own);
        let usable = rect(0.0, 0.0, 1280.0, 800.0);
        let mut batch = Batch::default();
        let state = fixture.state_mut();
        state.snap_to(win.id, half, (OutputId(0), usable), own, &mut batch);
        state.commit_batch(batch);
        app.roundtrip(fixture);
        take_size(&mut app.client, win.toplevel);
        app.roundtrip(fixture);
        assert_eq!(frame_of(fixture, win), half);
    });
    assert_eq!(frame_of(&fixture, &win), half);
    let windows = fixture.state().windows();
    let edges = TiledEdges {
        left: true,
        right: false,
        top: true,
        bottom: true,
    };
    assert_eq!(windows.snapped(win.id), Some(edges));
    assert_eq!(windows.restore(win.id), Some(own));
}

/// The monitor a window was on is away as it comes back, and a virtual output, which is shown to
/// others, is nearer to its place than the monitor there is: it is on that monitor.
#[test]
fn a_window_does_not_come_back_onto_a_virtual_output() {
    let state = state_dir();
    let wide = |width| OutputSpec {
        mode: (width, 800),
        scale: 120,
    };
    let outputs = [wide(1280), wide(4000)];
    let fixture = Fixture::with_outputs(&outputs).expect("a fixture");
    let mut fixture = started(fixture, state.path());
    let mut app = App::new(&mut fixture);
    let win = app.open(&mut fixture, "w");
    let was = rect(4600.0, 100.0, 500.0, 300.0);
    place(&mut fixture, &mut app, &win, was);
    let id = app.id.clone();
    ended(fixture, vec![app]);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mode = virtual_outputs::mode(1280, 720, 60).expect("a mode");
    let wanted = fixture.state_mut().want_virtual_output(mode);
    assert!(wanted.is_ok());
    let made = fixture.follow_virtual_outputs();
    let frame = fixture.state().output_frame(made[0]).expect("it");
    let left = f64::from(frame.logical_rect().left());
    assert!(left - was.right() < was.left() - 1280.0, "it is nearer");
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    assert!(app.is_window_restored(&win));
    let monitor = fixture.output_id();
    assert_eq!(fixture.state().windows().output_of(win.id), Some(monitor));
}

/// The monitor a window was on is away as it comes back: it is on another one, and goes home
/// as its monitor comes.
#[test]
fn a_window_of_a_monitor_that_is_away_is_reachable_and_goes_home() {
    let state = state_dir();
    let was = rect(1400.0, 100.0, 500.0, 300.0);
    let mut fixture = started(Fixture::two_outputs().expect("a fixture"), state.path());
    let mut app = App::new(&mut fixture);
    let win = app.open(&mut fixture, "w");
    place(&mut fixture, &mut app, &win, was);
    let id = app.id.clone();
    ended(fixture, vec![app]);

    // The one monitor there is, is another.
    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    assert!(app.is_window_restored(&win));
    assert_eq!(frame_of(&fixture, &win), rect(120.0, 100.0, 500.0, 300.0));
    let windows = fixture.state().windows();
    let home = windows.home(win.id).expect("a home").clone();
    assert_eq!(home.recorded(), was);

    fixture.plug_output("fixture-2", right_of_the_first(), HeadId(7));
    app.roundtrip(&mut fixture);
    assert_eq!(frame_of(&fixture, &win), was);
    assert_eq!(fixture.state().windows().home(win.id), None);
}

/// What a client asks for as every start asks for it gives way to what the user left; a
/// fullscreen is what it was started for.
#[test]
fn what_the_client_asks_for_first_gives_way_but_for_a_fullscreen() {
    let mut fixture = Fixture::new().expect("a fixture");
    let was = rect(200.0, 150.0, 500.0, 300.0);
    for fullscreen in [false, true] {
        let mut app = App::new(&mut fixture);
        let win = app.open(&mut fixture, "w");
        place(&mut fixture, &mut app, &win, was);
        let id = app.quit(&mut fixture);
        let mut app = App::again(&mut fixture, RESTORE, &id);
        let win = app.map(&mut fixture, "w", true, |client, toplevel| {
            let asked = if fullscreen {
                client.set_fullscreen(toplevel)
            } else {
                client.set_maximized(toplevel)
            };
            asked.expect("a request");
        });
        assert!(app.is_window_restored(&win));
        if fullscreen {
            assert!(app.first_configure(&win).fullscreen);
            let normal = WmOp::SetMode(win.id, WindowMode::Normal);
            apply(&mut fixture, &mut app, &win, normal);
        } else {
            assert_eq!(app.first_configure(&win), configure((500, 300)));
        }
        assert_eq!(mode(&fixture, &win), WindowMode::Normal);
        assert_eq!(frame_of(&fixture, &win), was);
        app.quit(&mut fixture);
    }
}

#[test]
fn a_window_added_anew_or_unknown_is_the_policys_to_place() {
    let mut fixture = Fixture::new().expect("a fixture");
    let was = rect(200.0, 150.0, 500.0, 300.0);
    let mut app = App::new(&mut fixture);
    let win = app.open(&mut fixture, "w");
    let first = frame_of(&fixture, &win);
    place(&mut fixture, &mut app, &win, was);
    let id = app.quit(&mut fixture);

    let mut app = App::again(&mut fixture, RESTORE, &id);
    let unknown = app.reopen(&mut fixture, "v");
    assert!(!app.is_window_restored(&unknown));
    assert_eq!(frame_of(&fixture, &unknown), first);
    app.client.destroy_toplevel(unknown.toplevel).expect("gone");
    let anew = app.open(&mut fixture, "w");
    assert!(!app.is_window_restored(&anew));
    assert_eq!(frame_of(&fixture, &anew), first);
    app.quit(&mut fixture);

    // What was remembered of it before it was added anew is forgotten.
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    assert_eq!(frame_of(&fixture, &win), first);
}

#[test]
fn a_renamed_window_comes_back_by_its_new_name_and_a_removed_one_does_not() {
    let mut fixture = Fixture::new().expect("a fixture");
    let was = rect(200.0, 150.0, 500.0, 300.0);
    let mut app = App::new(&mut fixture);
    for name in ["old", "gone"] {
        let win = app.open(&mut fixture, name);
        place(&mut fixture, &mut app, &win, was);
        if name == "old" {
            app.client.rename_in_session(win.named, "new");
        } else {
            app.client.remove_from_session(app.session, name);
        }
    }
    app.roundtrip(&mut fixture);
    let id = app.quit(&mut fixture);
    let mut app = App::again(&mut fixture, RESTORE, &id);
    for (name, restored) in [("new", true), ("old", false), ("gone", false)] {
        let win = app.reopen(&mut fixture, name);
        assert_eq!(app.is_window_restored(&win), restored, "{name}");
        assert_eq!(frame_of(&fixture, &win) == was, restored, "{name}");
    }
}

/// A client asks for a window to be restored, and by its first commit the window is not that
/// one any more: it is a new window's place it gets.
#[test]
fn a_window_that_left_its_session_before_its_first_commit_is_not_restored() {
    #[derive(Copy, Clone, Debug, PartialEq, Eq)]
    enum Leaves {
        Removed,
        SessionGone,
        TakenOver,
    }
    for how in [Leaves::Removed, Leaves::SessionGone, Leaves::TakenOver] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut app = App::new(&mut fixture);
        let win = app.open(&mut fixture, "w");
        let first = frame_of(&fixture, &win);
        place(
            &mut fixture,
            &mut app,
            &win,
            rect(200.0, 150.0, 500.0, 300.0),
        );
        let id = app.quit(&mut fixture);

        let mut app = App::again(&mut fixture, RESTORE, &id);
        let toplevel = app.client.create_toplevel_without_commit().expect("one");
        let session = app.session;
        let named = app.client.restore_in_session(session, toplevel, "w");
        let mut told = vec![named.expect("a request")];
        let mut other = None;
        match how {
            Leaves::Removed => {
                app.client.remove_from_session(session, "w");
                let anew = app.client.add_to_session(session, toplevel, "v");
                told.push(anew.expect("a request"));
            }
            Leaves::SessionGone => app.client.destroy_session(session),
            Leaves::TakenOver => {
                app.roundtrip(&mut fixture);
                other = Some(App::again(&mut fixture, RESTORE, &id));
            }
        }
        app.client.commit(toplevel).expect("the first commit");
        app.roundtrip(&mut fixture);
        take_size(&mut app.client, toplevel);
        app.roundtrip(&mut fixture);
        let events = told.iter().map(|&named| app.client.restored_after(named));
        assert_eq!(events.flatten().count(), 0, "{how:?}");
        let window = *super::window_ids(&fixture).last().expect("the window");
        let at = fixture.state().windows().rect(window);
        assert_eq!(at, Some(first), "{how:?}");
        // What is remembered is another client's to restore still.
        if let Some(mut other) = other {
            let win = other.reopen(&mut fixture, "w");
            assert!(other.is_window_restored(&win));
        }
    }
}

/// A window its client unmaps and maps again is not restored a second time.
#[test]
fn a_window_is_restored_once() {
    let mut fixture = Fixture::new().expect("a fixture");
    let was = rect(200.0, 150.0, 500.0, 300.0);
    let now = rect(50.0, 60.0, 400.0, 350.0);
    let (mut app, win) = again_after(&mut fixture, RESTORE, |fixture, app, win| {
        place(fixture, app, win, was);
    });
    place(&mut fixture, &mut app, &win, now);
    app.client.unmap(win.toplevel).expect("unmapped");
    app.roundtrip(&mut fixture);
    take_size(&mut app.client, win.toplevel);
    app.roundtrip(&mut fixture);
    assert!(app.is_window_restored(&win));
    assert_eq!(frame_of(&fixture, &win).origin(), now.origin());
}

/// An application that ends before its window maps leaves what is remembered as it was.
#[test]
fn a_window_that_never_mapped_is_remembered_as_before() {
    let mut fixture = Fixture::new().expect("a fixture");
    let was = rect(200.0, 150.0, 500.0, 300.0);
    let (app, _win) = again_after(&mut fixture, RESTORE, |fixture, app, win| {
        place(fixture, app, win, was);
    });
    let id = app.quit(&mut fixture);
    for commits in [false, true] {
        let mut app = App::again(&mut fixture, RESTORE, &id);
        let toplevel = app.client.create_toplevel_without_commit().expect("one");
        app.client
            .restore_in_session(app.session, toplevel, "w")
            .expect("a request");
        if commits {
            app.client.commit(toplevel).expect("committed");
        }
        app.roundtrip(&mut fixture);
        app.quit(&mut fixture);
    }
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    assert_eq!(frame_of(&fixture, &win), was);
}

/// The output its client asks for wins, and says which workspace: the remembered place is what
/// the window goes back to.
#[test]
fn a_fullscreen_on_another_output_is_the_clients_choice() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let was = rect(200.0, 150.0, 500.0, 300.0);
    let (_app, win) = {
        let mut app = App::new(&mut fixture);
        let win = app.open(&mut fixture, "w");
        place(&mut fixture, &mut app, &win, was);
        let id = app.quit(&mut fixture);
        let mut app = App::again(&mut fixture, RESTORE, &id);
        let win = app.map(&mut fixture, "w", true, |client, toplevel| {
            let asked = client.set_fullscreen_on(toplevel, "fixture-2");
            asked.expect("a request");
        });
        (app, win)
    };
    assert_eq!(mode(&fixture, &win), WindowMode::Fullscreen);
    assert_eq!(frame_of(&fixture, &win).origin(), Point::new(1280.0, 0.0));
}

/// What the clients do once the exit began is not how the user left them.
#[test]
fn nothing_is_remembered_once_the_exit_began() {
    let state = state_dir();
    let was = rect(200.0, 150.0, 500.0, 300.0);
    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::new(&mut fixture);
    let win = app.open(&mut fixture, "w");
    place(&mut fixture, &mut app, &win, was);
    let id = app.id.clone();
    fixture.state_mut().end_session_restore();
    place(&mut fixture, &mut app, &win, rect(0.0, 0.0, 400.0, 350.0));
    app.client.rename_in_session(win.named, "v");
    app.client.remove_from_session(app.session, "v");
    app.client.remove_session(app.session);
    app.roundtrip(&mut fixture);
    let late = App::new(&mut fixture);
    ended(fixture, vec![app, late]);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    assert!(app.is_window_restored(&win));
    assert_eq!(frame_of(&fixture, &win), was);
}

/// A second kokeWM of the same state directory (one nested in the first) remembers its own
/// clients' windows while it runs, and leaves the file to the first.
#[test]
fn another_kokewm_of_the_directory_keeps_its_own() {
    let state = state_dir();
    let mut first = started(Fixture::new().expect("a fixture"), state.path());
    let mut second = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::new(&mut first);
    app.open(&mut first, "w");
    let id = app.id.clone();
    assert!(!App::again(&mut second, RESTORE, &id).is_restored());
    let mut other = App::new(&mut second);
    other.open(&mut second, "w");
    let others = other.quit(&mut second);
    assert!(App::again(&mut second, RESTORE, &others).is_restored());
    ended(first, vec![app]);
    ended(second, Vec::new());
    let mut third = started(Fixture::new().expect("a fixture"), state.path());
    assert!(App::again(&mut third, RESTORE, &id).is_restored());
    assert!(!App::again(&mut third, RESTORE, &others).is_restored());
}

fn configured(fixture: &mut Fixture, restore: bool) {
    fixture.state_mut().use_config(Config {
        session: SessionConfig {
            restore,
            ..SessionConfig::default()
        },
        ..Config::default()
    });
}

#[test]
fn restore_off_shows_no_global_and_remembers_nothing_more() {
    let state = state_dir();
    let was = rect(200.0, 150.0, 500.0, 300.0);
    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::new(&mut fixture);
    let win = app.open(&mut fixture, "w");
    place(&mut fixture, &mut app, &win, was);
    let id = app.quit(&mut fixture);
    let mut forgets = App::new(&mut fixture);
    let forgotten = forgets.id.clone();
    let told = fixture.connect().expect("a client");

    configured(&mut fixture, false);
    let mut late = fixture.connect().expect("a client");
    assert!(late.get_session(RESTORE, Some(&id)).is_err(), "no global");
    // One that was told of it before is served all the same. Its session is its own still,
    // and nothing of it is restored or remembered.
    let mut told = App::asking(&mut fixture, told, RESTORE, Some(&id));
    assert!(told.is_restored());
    let win = told.reopen(&mut fixture, "w");
    assert!(!told.is_window_restored(&win));
    assert_ne!(frame_of(&fixture, &win), was);
    let new = told.client.get_session(SessionReason::Launch, None);
    told.roundtrip(&mut fixture);
    let new = told.client.session_id(new.expect("bound")).expect("new");
    told.quit(&mut fixture);
    // What an application wants forgotten is.
    forgets.client.remove_session(forgets.session);
    forgets.roundtrip(&mut fixture);
    forgets.quit(&mut fixture);

    configured(&mut fixture, true);
    for unknown in [&forgotten, &new] {
        assert!(!App::again(&mut fixture, RESTORE, unknown).is_restored());
    }
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    assert_eq!(frame_of(&fixture, &win), was);
    ended(fixture, vec![app]);
}

/// Turned off before kokeWM starts, the file is as it was; turned on again while it runs, the
/// sessions are read then.
#[test]
fn restore_off_from_the_start_leaves_the_file() {
    let state = state_dir();
    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::new(&mut fixture);
    app.open(&mut fixture, "w");
    let id = app.id.clone();
    ended(fixture, vec![app]);
    let file = state.path().join("sessions/toplevels.json");
    let before = std::fs::read(&file).expect("the file");
    let mut fixture = Fixture::new().expect("a fixture");
    configured(&mut fixture, false);
    let fixture = started(fixture, state.path());
    ended(fixture, Vec::new());
    assert_eq!(std::fs::read(&file).expect("the file"), before);
    let mut fixture = Fixture::new().expect("a fixture");
    configured(&mut fixture, false);
    let mut fixture = started(fixture, state.path());
    configured(&mut fixture, true);
    assert!(App::again(&mut fixture, RESTORE, &id).is_restored());
}

/// A flatpak's window comes back too, after kokeWM's restart.
#[test]
fn a_sandboxed_applications_window_comes_back() {
    let state = state_dir();
    let was = rect(200.0, 150.0, 500.0, 300.0);
    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let client = connect_sandboxed(&mut fixture, Some("org.a"));
    let mut app = App::asking(&mut fixture, client, SessionReason::Launch, None);
    let win = app.open(&mut fixture, "w");
    place(&mut fixture, &mut app, &win, was);
    let id = app.id.clone();
    ended(fixture, vec![app]);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let client = connect_sandboxed(&mut fixture, Some("org.a"));
    let mut app = App::asking(&mut fixture, client, RESTORE, Some(&id));
    let win = app.reopen(&mut fixture, "w");
    assert!(app.is_window_restored(&win));
    assert_eq!(frame_of(&fixture, &win), was);
}
