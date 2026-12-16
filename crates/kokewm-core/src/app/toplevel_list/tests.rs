// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m3-plan 5 章 T1): the toplevel list ext-foreign-toplevel-list tells, and its events.

use std::collections::BTreeSet;

use koke_geom::{Point, Rect};
use tracing::Level;

use crate::app::policy::bridge::Effect;
use crate::input::OutputId;
use crate::testkit::client::{ClientToplevel, ForeignToplevel, ShmContents, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::log_capture::capture;
use crate::wm::WindowId;
use crate::wm::export::ToplevelInfo;
use crate::wm::ops::WmOp;

/// A client with a window mapped as `app_id` titled `title`.
fn titled(fixture: &mut Fixture, app_id: &str, title: &str) -> (TestClient, ClientToplevel) {
    let mut client = fixture.connect().unwrap();
    let toplevel = fixture
        .map_toplevel_with(&mut client, ShmContents::Zero, |client, toplevel| {
            client.set_app_id(toplevel, app_id)?;
            client.set_title(toplevel, title)
        })
        .unwrap();
    (client, toplevel)
}

/// A client that bound the toplevel list.
fn lister(fixture: &mut Fixture) -> TestClient {
    let mut lister = fixture.connect().unwrap();
    lister.bind_toplevel_list().unwrap();
    fixture.roundtrip(&mut lister).unwrap();
    lister
}

fn settle(fixture: &mut Fixture, clients: &mut [&mut TestClient]) {
    fixture.settle(clients).unwrap();
}

/// An identifier as the protocol wants it: 1 to 32 printable ASCII bytes.
fn assert_identifier(identifier: &str) {
    assert!(
        (1..=32).contains(&identifier.len()) && identifier.bytes().all(|b| b.is_ascii_graphic()),
        "{identifier:?}"
    );
}

#[test]
fn a_client_that_binds_the_list_is_told_of_every_mapped_toplevel() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, _) = titled(&mut fixture, "foot", "~/src");
    let (mut other, _) = titled(&mut fixture, "firefox", "kokeWM");
    let mut lister = lister(&mut fixture);
    settle(&mut fixture, &mut [&mut app, &mut other, &mut lister]);

    let told = lister.foreign_toplevels();
    let apps: Vec<(&str, &str, usize)> = told
        .iter()
        .map(|t| (t.app_id.as_str(), t.title.as_str(), t.dones))
        .collect();
    assert_eq!(apps, [("foot", "~/src", 1), ("firefox", "kokeWM", 1)]);
    for t in &told {
        assert_identifier(&t.identifier);
        assert!(!t.closed);
    }
    assert_ne!(told[0].identifier, told[1].identifier);
}

#[test]
fn a_toplevel_mapped_later_and_its_changes_are_told() {
    let mut fixture = Fixture::new().unwrap();
    let mut lister = lister(&mut fixture);
    assert_eq!(lister.foreign_toplevels(), []);
    let (mut app, toplevel) = titled(&mut fixture, "foot", "one");
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let [first] = lister.foreign_toplevels().try_into().unwrap();
    assert_eq!((first.title.as_str(), first.dones), ("one", 1));

    app.set_title(toplevel, "two").unwrap();
    app.commit(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let [now] = lister.foreign_toplevels().try_into().unwrap();
    assert_eq!(
        now,
        ForeignToplevel {
            title: "two".into(),
            dones: 2,
            ..first.clone()
        }
    );

    app.set_app_id(toplevel, "org.codeberg.dnkl.foot").unwrap();
    app.commit(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let [now] = lister.foreign_toplevels().try_into().unwrap();
    assert_eq!(
        (now.app_id.as_str(), now.dones),
        ("org.codeberg.dnkl.foot", 3)
    );
    assert_eq!(now.identifier, first.identifier);

    // A commit that changes nothing the list tells sends nothing.
    app.commit(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(lister.foreign_toplevels()[0].dones, 3);
}

/// The identifier lives as long as the mapping (ext-foreign-toplevel-list): an unmapped
/// toplevel is closed, and the same window mapped again is a new toplevel with a new
/// identifier.
#[test]
fn an_unmapped_toplevel_is_closed_and_comes_back_as_a_new_one() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, toplevel) = titled(&mut fixture, "foot", "~");
    let mut lister = lister(&mut fixture);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let first = lister.foreign_toplevels()[0].identifier.clone();

    app.unmap(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let told = lister.foreign_toplevels();
    assert!(told[0].closed, "{told:?}");

    fixture.roundtrip(&mut app).unwrap();
    app.ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let told = lister.foreign_toplevels();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(!told[1].closed);
    assert_identifier(&told[1].identifier);
    assert_ne!(told[1].identifier, first);

    drop(app);
    for _ in 0..1000 {
        settle(&mut fixture, &mut [&mut lister]);
        if lister.foreign_toplevels()[1].closed {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the toplevel of a client that went is not closed");
}

#[test]
fn a_stopped_list_finishes() {
    let mut fixture = Fixture::new().unwrap();
    let mut lister = lister(&mut fixture);
    lister.stop_toplevel_list();
    settle(&mut fixture, &mut [&mut lister]);
    assert!(lister.toplevel_list_finished());
    let (mut app, _) = titled(&mut fixture, "foot", "~");
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(lister.foreign_toplevels(), []);
}

/// Toplevels leave the list in any order and a client that binds it later is told exactly
/// the ones still mapped: each of the six ordered removals of two of three toplevels, on a
/// fixture of its own (CP-M5b-0's S-1). kokeWM removes every toplevel from Smithay's list
/// (`remove_toplevel`) while it still holds its handle, so the list never has a dropped entry
/// in front of a live one: the case Smithay's 023b78b fixed (ADR-002, the M5b bump) does not
/// arise here, and this guard holds before and after it.
#[test]
fn a_client_binding_later_is_told_the_toplevels_left_whichever_went_first() {
    fn settle_all(
        fixture: &mut Fixture,
        windows: &mut [(TestClient, ClientToplevel)],
        early: &mut TestClient,
    ) {
        let mut clients: Vec<&mut TestClient> =
            windows.iter_mut().map(|(client, _)| client).collect();
        clients.push(early);
        settle(fixture, &mut clients);
    }
    const TITLES: [&str; 3] = ["a", "b", "c"];
    let told = |lister: &TestClient| -> Vec<(String, bool)> {
        lister
            .foreign_toplevels()
            .into_iter()
            .map(|t| (t.title, t.closed))
            .collect()
    };
    let orders = [[0, 1], [0, 2], [1, 0], [1, 2], [2, 0], [2, 1]];
    for order in orders {
        let mut fixture = Fixture::new().unwrap();
        let mut windows: Vec<_> = TITLES
            .iter()
            .map(|title| titled(&mut fixture, "foot", title))
            .collect();
        let mut early = lister(&mut fixture);
        settle_all(&mut fixture, &mut windows, &mut early);

        for &gone in &order {
            let (client, toplevel) = &mut windows[gone];
            client.unmap(*toplevel).unwrap();
            settle_all(&mut fixture, &mut windows, &mut early);
        }
        let expected: Vec<(String, bool)> = TITLES
            .iter()
            .enumerate()
            .map(|(i, title)| ((*title).to_owned(), order.contains(&i)))
            .collect();
        assert_eq!(told(&early), expected, "removed in the order {order:?}");

        let left = (0..TITLES.len()).find(|i| !order.contains(i)).unwrap();
        let mut late = lister(&mut fixture);
        settle(&mut fixture, &mut [&mut windows[left].0, &mut late]);
        assert_eq!(
            told(&late),
            [(TITLES[left].to_owned(), false)],
            "removed in the order {order:?}"
        );
    }
}

/// m3-plan 3.51: what kokeWM logs of the list names no title.
#[test]
fn the_logs_name_no_title() {
    const MARKER: &str = "kokewm-title-marker-7f3a";
    let mut fixture = Fixture::new().unwrap();
    let ((), log) = capture(|| {
        let mut lister = lister(&mut fixture);
        let (mut app, toplevel) = titled(&mut fixture, "foot", MARKER);
        app.set_title(toplevel, &format!("{MARKER} 2")).unwrap();
        app.commit(toplevel).unwrap();
        settle(&mut fixture, &mut [&mut app, &mut lister]);
        assert_eq!(lister.foreign_toplevels()[0].title, format!("{MARKER} 2"));
        app.unmap(toplevel).unwrap();
        settle(&mut fixture, &mut [&mut app, &mut lister]);
    });
    for event in log.at_or_above(Level::DEBUG) {
        assert!(
            !format!("{event:?}").contains(MARKER),
            "a title in the log: {event:?}"
        );
    }
}

/// The generation is the launch's start in nanoseconds, cut to 32 bits; the identifier is
/// it in 8 hex digits, a dot and the id (`kokectl debug toplevels` prints the same).
#[test]
fn the_identifier_is_the_launch_generation_and_the_id() {
    use std::time::Duration;

    use koke_time::MonoTime;

    use super::launch_generation;

    let at = |nanos: u64| MonoTime::from_since_origin(Duration::from_nanos(nanos));
    assert_eq!(launch_generation(at((1 << 32) + 0x2a)), 0x2a);
    assert_ne!(launch_generation(at(1_000)), launch_generation(at(1_001)));

    let mut fixture = Fixture::new().unwrap();
    let (mut app, _) = titled(&mut fixture, "foot", "~");
    let mut lister = lister(&mut fixture);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let list = fixture.state().toplevel_list();
    let id = list.list()[0].id;
    let identifier = list.identifier(id);
    assert_eq!(lister.foreign_toplevels()[0].identifier, identifier);
    let (generation, n) = identifier.split_once('.').unwrap();
    assert_eq!(generation.len(), 8);
    assert!(generation.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(n, id.get().to_string());
}

/// A buffer wider than the left output of `Fixture::two_outputs` (1280 logical px): a
/// window mapped at the origin with it reaches into the right one.
const WIDE: ShmContents = ShmContents::SizedPattern {
    width: 1400,
    height: 48,
};

/// The fixture's only window.
fn only_window(fixture: &Fixture) -> WindowId {
    let windows = fixture.state().windows();
    assert_eq!(windows.len(), 1, "one window");
    windows.iter().map(|(id, _)| id).next().unwrap()
}

/// The toplevel list's only toplevel, brought up to date.
fn only_toplevel(fixture: &mut Fixture) -> ToplevelInfo {
    fixture.state_mut().refresh_published();
    let [toplevel] = fixture.state().toplevel_list().list() else {
        panic!("{:?}", fixture.state().toplevel_list().list());
    };
    toplevel.clone()
}

fn outputs(of: &[OutputId]) -> BTreeSet<OutputId> {
    of.iter().copied().collect()
}

/// m6-plan W1's L2: a window drawn across two outputs is on both taskbars, its primary
/// output (where it is drawn most) is the one ext-foreign-toplevel-list's and Introspect's
/// readers see; minimized, it is on its primary output alone, and restored on both again.
/// ext-foreign-toplevel-list, which tells no state nor output, is told nothing of it.
#[test]
fn a_window_across_two_outputs_is_on_both_and_minimized_on_its_primary_one() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let [left, right] = fixture.output_ids().try_into().unwrap();
    let mut lister = lister(&mut fixture);
    let mut app = fixture.connect().unwrap();
    fixture
        .map_toplevel_with(&mut app, WIDE, |_, _| Ok(()))
        .unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let id = only_window(&fixture);
    let mapped = only_toplevel(&mut fixture);
    assert_eq!(mapped.output, Some(left));
    assert_eq!(mapped.shell_outputs, outputs(&[left, right]));
    let dones = lister.foreign_toplevels()[0].dones;

    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMinimized(id, true)));
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let minimized = only_toplevel(&mut fixture);
    assert!(minimized.state.minimized);
    assert_eq!(minimized.output, Some(left));
    assert_eq!(minimized.shell_outputs, outputs(&[left]));
    assert_eq!(minimized.id, mapped.id);

    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMinimized(id, false)));
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let restored = only_toplevel(&mut fixture);
    assert!(!restored.state.minimized);
    assert_eq!(restored.shell_outputs, outputs(&[left, right]));
    assert_eq!(lister.foreign_toplevels()[0].dones, dones);
}

/// A window minimized on the right output, which then goes: kokeWM moves it onto the left
/// one, which becomes its primary output and its taskbar's, while it stays minimized.
#[test]
fn a_minimized_window_whose_output_goes_is_on_the_one_it_moved_to() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let [left, right] = fixture.output_ids().try_into().unwrap();
    let mut app = fixture.connect().unwrap();
    fixture.map_toplevel(&mut app).unwrap();
    let id = only_window(&fixture);
    let size = fixture.state().windows().world().windows[0].rect.size();
    let there = Rect::new(Point::new(1400.0, 100.0), size).unwrap();
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, there)));
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMinimized(id, true)));
    settle(&mut fixture, &mut [&mut app]);
    let minimized = only_toplevel(&mut fixture);
    assert_eq!(
        (minimized.output, minimized.shell_outputs),
        (Some(right), outputs(&[right]))
    );

    fixture.remove_output(right);
    settle(&mut fixture, &mut [&mut app]);
    let moved = only_toplevel(&mut fixture);
    assert!(moved.state.minimized);
    assert_eq!(
        (moved.output, moved.shell_outputs),
        (Some(left), outputs(&[left]))
    );
    assert_eq!(moved.id, minimized.id);
}

/// What the client asks of its window's size mode, and that it is a dialog, are told.
#[test]
fn the_size_mode_and_the_parent_are_told() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, toplevel) = titled(&mut fixture, "foot", "~");
    app.set_maximized(toplevel).unwrap();
    app.commit(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut app]);
    fixture.roundtrip(&mut app).unwrap();
    app.ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .unwrap();
    settle(&mut fixture, &mut [&mut app]);
    let maximized = only_toplevel(&mut fixture);
    assert!(maximized.state.maximized && !maximized.state.fullscreen);

    app.set_fullscreen(toplevel).unwrap();
    app.commit(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut app]);
    app.ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .unwrap();
    settle(&mut fixture, &mut [&mut app]);
    let fullscreen = only_toplevel(&mut fixture);
    assert!(fullscreen.state.fullscreen && !fullscreen.state.maximized);

    fixture
        .map_toplevel_with(&mut app, ShmContents::Zero, |client, dialog| {
            client.set_parent(dialog, toplevel)
        })
        .unwrap();
    settle(&mut fixture, &mut [&mut app]);
    fixture.state_mut().refresh_published();
    let list = fixture.state().toplevel_list().list().to_vec();
    assert_eq!(list.len(), 2, "{list:?}");
    assert_eq!((list[0].parent, list[1].parent), (None, Some(list[0].id)));

    app.unmap(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut app]);
    let orphan = only_toplevel(&mut fixture);
    assert_eq!((orphan.id, orphan.parent), (list[1].id, None));
}
