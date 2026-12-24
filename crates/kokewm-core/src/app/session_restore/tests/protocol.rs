// SPDX-License-Identifier: GPL-3.0-or-later
//! The protocol's requests, errors and events, and the lives of its objects
//! (`protocols::xdg_session_management`'s documentation).

use super::{App, connect_sandboxed, error_of, take_size};
use crate::app::census_keys::SESSION_HANDLES;
use crate::testkit::client::{SessionEvent, SessionReason, TestClient};
use crate::testkit::fixture::Fixture;

const MANAGER: &str = "xdg_session_manager_v1";
const SESSION: &str = "xdg_session_v1";

/// The error the requests of `ask` end the client of a new session with.
fn refused(ask: impl FnOnce(&mut Fixture, &mut App)) -> (String, u32) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut app = App::new(&mut fixture);
    ask(&mut fixture, &mut app);
    error_of(fixture.roundtrip(&mut app.client))
}

fn error(interface: &str, code: u32) -> (String, u32) {
    (interface.to_owned(), code)
}

#[test]
fn a_new_session_gets_an_id_of_its_own() {
    let mut fixture = Fixture::new().expect("a fixture");
    let one = App::new(&mut fixture);
    let two = App::new(&mut fixture);
    assert_ne!(one.id, two.id);
    assert_eq!(one.id.len(), 32, "128 bits of the kernel's randomness");
    let unknown = App::again(&mut fixture, SessionReason::Recover, "nobody's");
    assert!(!unknown.is_restored());
    assert_ne!(unknown.id, "nobody's", "an id is never a client's choice");
}

#[test]
fn a_session_is_restored_by_its_id() {
    let mut fixture = Fixture::new().expect("a fixture");
    let app = App::new(&mut fixture);
    let id = app.quit(&mut fixture);
    let mut app = App::again(&mut fixture, SessionReason::Launch, &id);
    assert!(app.is_restored());
    // Its object goes, and the same client asks again.
    app.client.destroy_session(app.session);
    let session = app
        .client
        .get_session(SessionReason::Recover, Some(&id))
        .expect("a session");
    app.roundtrip(&mut fixture);
    assert_eq!(app.client.session_events(session), [SessionEvent::Restored]);
}

#[test]
fn a_removed_session_is_unknown() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut app = App::new(&mut fixture);
    app.client.remove_session(app.session);
    app.roundtrip(&mut fixture);
    let id = app.quit(&mut fixture);
    let again = App::again(&mut fixture, SessionReason::Launch, &id);
    assert!(!again.is_restored());
}

#[test]
fn a_client_that_asks_for_a_session_it_uses_is_ended() {
    let refused = refused(|_, app| {
        let id = app.id.clone();
        app.client
            .get_session(SessionReason::Launch, Some(&id))
            .expect("a request");
    });
    assert_eq!(refused, error(MANAGER, 1));
}

/// A client that asks for ever more sessions gets them, and they do nothing.
#[test]
fn a_client_uses_so_many_sessions_at_once() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut app = App::new(&mut fixture);
    let more: Vec<_> = (0..64)
        .map(|_| app.client.get_session(SessionReason::Launch, None))
        .collect::<Result<_, _>>()
        .expect("requests");
    app.roundtrip(&mut fixture);
    let win = app.open(&mut fixture, "w");
    let last = *more.last().expect("one");
    app.client
        .add_to_session(last, win.toplevel, "w")
        .expect("a request");
    app.client.remove_from_session(last, "w");
    app.roundtrip(&mut fixture);
    let ids: Vec<_> = more
        .iter()
        .map(|&session| app.client.session_id(session).expect("created"))
        .collect();
    app.quit(&mut fixture);
    for (id, known) in [(&ids[62], true), (&ids[63], false)] {
        let again = App::again(&mut fixture, SessionReason::Recover, id);
        assert_eq!(again.is_restored(), known, "{id}");
    }
}

#[test]
fn a_reason_and_strings_of_no_meaning_end_the_client() {
    let reason = refused(|_, app| {
        app.client.get_session_for_no_reason().expect("a request");
    });
    assert_eq!(reason, error(MANAGER, 3));
    // What the bindings make of bytes that are not UTF-8.
    let id = refused(|_, app| {
        app.client
            .get_session(SessionReason::Launch, Some("a\u{fffd}"))
            .expect("a request");
    });
    assert_eq!(id, error(MANAGER, 2));
    for restore in [false, true] {
        let name = refused(|_, app| {
            let toplevel = app.client.create_toplevel_without_commit().expect("one");
            let session = app.session;
            let _named = if restore {
                app.client.restore_in_session(session, toplevel, "\u{fffd}")
            } else {
                app.client.add_to_session(session, toplevel, "\u{fffd}")
            };
        });
        assert_eq!(name, error(SESSION, 3));
    }
    // And that this is what they make of them.
    let renamed = refused(|fixture, app| {
        let win = app.open(fixture, "w");
        app.client.rename_in_session_to_bytes(win.named, c"a\xff");
    });
    assert_eq!(renamed, error(SESSION, 3));
}

#[test]
fn a_name_is_one_toplevels() {
    for restore in [false, true] {
        let twice = refused(|fixture, app| {
            app.open(fixture, "w");
            let toplevel = app.client.create_toplevel_without_commit().expect("one");
            let session = app.session;
            let _named = if restore {
                app.client.restore_in_session(session, toplevel, "w")
            } else {
                app.client.add_to_session(session, toplevel, "w")
            };
        });
        assert_eq!(twice, error(SESSION, 1), "restore: {restore}");
    }
    let renamed = refused(|fixture, app| {
        app.open(fixture, "a");
        let b = app.open(fixture, "b");
        app.client.rename_in_session(b.named, "a");
    });
    assert_eq!(renamed, error(SESSION, 1));
}

/// A name its toplevel left is free: GTK opens a window again under the name it had.
#[test]
fn the_name_of_a_toplevel_that_went_is_free() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut app = App::new(&mut fixture);
    let win = app.open(&mut fixture, "w");
    app.client
        .destroy_toplevel(win.toplevel)
        .expect("destroyed");
    let win = app.open(&mut fixture, "w");
    assert!(!app.is_window_restored(&win), "added anew");
    app.client
        .destroy_toplevel(win.toplevel)
        .expect("destroyed");
    let win = app.reopen(&mut fixture, "w");
    assert!(app.is_window_restored(&win));
    // The same name again is no change.
    app.client.rename_in_session(win.named, "w");
    app.client.rename_in_session(win.named, "v");
    let other = app.open(&mut fixture, "w");
    app.client.rename_in_session(other.named, "u");
    app.roundtrip(&mut fixture);
}

#[test]
fn a_toplevel_is_in_one_session() {
    let twice = |other: bool| {
        refused(|fixture, app| {
            let win = app.open(fixture, "w");
            let session = if other {
                let session = app.client.get_session(SessionReason::Launch, None);
                session.expect("another session")
            } else {
                app.session
            };
            let _named = app.client.add_to_session(session, win.toplevel, "v");
        })
    };
    assert_eq!(twice(false), error(SESSION, 4));
    assert_eq!(twice(true), error(SESSION, 4));
}

#[test]
fn a_toplevel_is_restored_before_its_first_commit() {
    for mapped in [false, true] {
        let late = refused(|fixture, app| {
            let toplevel = app.client.create_toplevel().expect("committed once");
            if mapped {
                fixture.roundtrip(&mut app.client).expect("a roundtrip");
                take_size(&mut app.client, toplevel);
                fixture.roundtrip(&mut app.client).expect("a roundtrip");
            }
            let _named = app.client.restore_in_session(app.session, toplevel, "w");
        });
        assert_eq!(late, error(SESSION, 2), "mapped: {mapped}");
    }
    // One that is only added may be mapped.
    let mut fixture = Fixture::new().expect("a fixture");
    let mut app = App::new(&mut fixture);
    let toplevel = fixture.map_toplevel(&mut app.client).expect("mapped");
    app.client
        .add_to_session(app.session, toplevel, "w")
        .expect("a request");
    app.roundtrip(&mut fixture);
}

/// A removed toplevel's name and the toplevel itself are free, and its object is inert.
#[test]
fn a_removed_toplevel_may_be_added_again() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut app = App::new(&mut fixture);
    let win = app.open(&mut fixture, "w");
    app.client.remove_from_session(app.session, "w");
    app.client.remove_from_session(app.session, "nothing");
    app.client.rename_in_session(win.named, "inert");
    app.client
        .add_to_session(app.session, win.toplevel, "w")
        .expect("a request");
    app.client.rename_in_session(win.named, "w");
    app.roundtrip(&mut fixture);
}

#[test]
fn another_client_takes_the_session_over() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut first = App::new(&mut fixture);
    let win = first.open(&mut fixture, "w");
    let mut second = App::again(&mut fixture, SessionReason::Recover, &first.id);
    assert!(second.is_restored());
    let taken = second.reopen(&mut fixture, "w");
    assert!(second.is_window_restored(&taken), "the name is free");
    first.roundtrip(&mut fixture);
    let [SessionEvent::Created(_), SessionEvent::Replaced] =
        first.client.session_events(first.session)
    else {
        panic!("replaced once");
    };
    // The first's objects do nothing, wrong as what they ask may be.
    first.client.rename_in_session(win.named, "\u{fffd}");
    first.client.remove_from_session(first.session, "w");
    for _ in 0..2 {
        first
            .client
            .add_to_session(first.session, win.toplevel, "w")
            .expect("a request");
    }
    first.client.remove_session(first.session);
    first.roundtrip(&mut fixture);
    let id = second.quit(&mut fixture);
    let mut third = App::again(&mut fixture, SessionReason::Recover, &id);
    let win = third.reopen(&mut fixture, "w");
    assert!(third.is_window_restored(&win), "nothing was forgotten");
}

/// Another application's session is unknown to a sandboxed one, and the other way around: it
/// is neither restored nor taken over.
#[test]
fn a_sandboxed_application_has_its_own_sessions_alone() {
    let mut fixture = Fixture::new().expect("a fixture");
    let connect = |fixture: &mut Fixture, who: Option<&str>| -> TestClient {
        match who {
            Some("user") => fixture.connect().expect("a client"),
            app_id => connect_sandboxed(fixture, app_id),
        }
    };
    let everyone = [Some("user"), Some("org.a"), Some("org.b"), None];
    for owner in everyone {
        for asker in everyone {
            let client = connect(&mut fixture, owner);
            let mut app = App::asking(&mut fixture, client, SessionReason::Launch, None);
            let client = connect(&mut fixture, asker);
            let id = app.id.clone();
            let other = App::asking(&mut fixture, client, SessionReason::Launch, Some(&id));
            // A sandbox that does not say whose it is has none to ask for.
            let same = owner == asker && owner.is_some();
            assert_eq!(other.is_restored(), same, "{asker:?} asks for {owner:?}'s");
            app.roundtrip(&mut fixture);
            let events = app.client.session_events(app.session);
            assert_eq!(events.contains(&SessionEvent::Replaced), same);
            app.quit(&mut fixture);
            other.quit(&mut fixture);
        }
    }
}

#[test]
fn the_objects_may_go_in_any_order() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut app = App::new(&mut fixture);
    let win = app.open(&mut fixture, "a");
    let count = |fixture: &Fixture| fixture.census().count(SESSION_HANDLES);
    assert_eq!(count(&fixture), 3);
    app.client.destroy_session_manager();
    app.client.destroy_toplevel_session(win.named);
    app.roundtrip(&mut fixture);
    assert_eq!(count(&fixture), 1);
    // The toplevel is in the session still.
    let named = app
        .client
        .add_to_session(app.session, win.toplevel, "b")
        .expect("a request");
    assert_eq!(
        error_of(fixture.roundtrip(&mut app.client)),
        error(SESSION, 4)
    );
    let _ended = named;
    drop(app);

    let mut app = App::new(&mut fixture);
    let win = app.open(&mut fixture, "a");
    app.client.destroy_session(app.session);
    app.client.rename_in_session(win.named, "b");
    app.client
        .destroy_toplevel(win.toplevel)
        .expect("destroyed");
    app.client.destroy_toplevel_session(win.named);
    app.client.destroy_session_manager();
    app.roundtrip(&mut fixture);
    assert_eq!(count(&fixture), 0);
}

#[test]
fn a_client_that_goes_leaves_nothing_of_the_protocol() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut app = App::new(&mut fixture);
    app.open(&mut fixture, "a");
    app.open(&mut fixture, "b");
    app.quit(&mut fixture);
    assert_eq!(fixture.census().count(SESSION_HANDLES), 0);
}

/// A toplevel without a window (its surface went first) has a name as any other, until it goes.
#[test]
fn a_toplevel_whose_surface_went_first_frees_its_name() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut app = App::new(&mut fixture);
    let before = fixture.census().count(SESSION_HANDLES);
    for _ in 0..2 {
        let toplevel = app.client.create_toplevel_without_commit().expect("one");
        app.client
            .destroy_surface_alone(toplevel)
            .expect("a request");
        let named = app
            .client
            .add_to_session(app.session, toplevel, "w")
            .expect("a request");
        app.roundtrip(&mut fixture);
        app.client.destroy_role(toplevel).expect("a request");
        app.client.destroy_toplevel_session(named);
        app.roundtrip(&mut fixture);
        assert_eq!(fixture.census().count(SESSION_HANDLES), before);
    }
}
