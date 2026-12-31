// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a finger is on the desktop and on the surface it is on, and what may have it.

use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use super::TouchSaid::{Down, Frame, Motion, Up};
use super::*;
use crate::testkit::client::{LayerSpec, PopupParent, PopupSpec, ShmContents};

/// A client that takes the fingers, with one window of `size`.
fn aware_of(f: &mut Fixture, (width, height): (i32, i32)) -> (TestClient, ClientToplevel) {
    let mut client = f.connect().expect("a client");
    f.roundtrip(&mut client).expect("a roundtrip");
    client.take_touch().expect("the fingers");
    let contents = ShmContents::White { width, height };
    let window = f
        .map_toplevel_with(&mut client, contents, |_, _| Ok(()))
        .expect("a window");
    told(f, &mut client);
    (client, window)
}

fn close((x, y): (f64, f64), to: (f64, f64)) {
    // wl_fixed has 1/256.
    let near = (x - to.0).abs() < 0.01 && (y - to.1).abs() < 0.01;
    assert!(near, "({x}, {y}) is not {to:?}");
}

/// Where the first finger that came down did.
fn landed(said: &[TouchSaid]) -> (Option<ClientSurface>, (f64, f64)) {
    said.iter()
        .find_map(|said| match *said {
            Down(_, surface, x, y) => Some((surface, (x, y))),
            _ => None,
        })
        .expect("a finger")
}

/// Where the last motion went.
fn moved(said: &[TouchSaid]) -> (f64, f64) {
    let motions = said.iter().rev();
    (motions.filter_map(|said| match *said {
        Motion(_, x, y) => Some((x, y)),
        _ => None,
    }))
    .next()
    .expect("a motion")
}

#[test]
fn a_finger_on_a_scaled_and_turned_output_is_where_it_shows() {
    // Where the panel's (0.1, 0.2) is on the picture, as fractions of it.
    let turns = [
        (Transform::Normal, (0.1, 0.2)),
        (Transform::_90, (0.8, 0.1)),
        (Transform::_180, (0.9, 0.8)),
        (Transform::_270, (0.2, 0.9)),
        (Transform::Flipped, (0.9, 0.2)),
    ];
    for (turn, (x, y)) in turns {
        let mut f = Fixture::new().expect("a fixture");
        plug(&mut f, touch_screen(PANEL, "a panel"));
        // 1200x800 at 1.5.
        let frame = frame((1200, 800), 180, turn);
        f.change_output(frame);
        let shown = frame.logical_rect().to_f64();
        let (mut client, window) = aware_of(&mut f, (900, 900));
        let id = window_ids(&f)[0];
        place_window(&mut f, id, 0.0, 0.0);
        let mut hand = Hand::new(PANEL);
        hand.does(&mut f, &[(0, FingerAction::Down([0.1, 0.2]))]);
        hand.does(&mut f, &[(0, FingerAction::Motion([0.2, 0.2]))]);
        hand.up(&mut f, 0);
        let said = fingers(&mut f, &mut client);
        let (surface, at) = landed(&said);
        assert_eq!(surface, on(window), "{turn:?}");
        close(at, (x * shown.width(), y * shown.height()));
        assert_at_rest(&f);
    }
}

#[test]
fn the_outputs_change_during_a_touch_moves_no_finger() {
    let mut f = Fixture::new().expect("a fixture");
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let (mut client, _) = aware_of(&mut f, (1200, 700));
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 100.0, 200.0);
    f.change_output(frame((1280, 800), 120, Transform::_180));
    let id = window_ids(&f)[0];
    place_window(&mut f, id, 0.0, 0.0);
    fingers(&mut f, &mut client);
    hand.moves(&mut f, 0, 110.0, 200.0);
    close(moved(&fingers(&mut f, &mut client)), (110.0, 200.0));
    hand.up(&mut f, 0);
    hand.down(&mut f, 0, 200.0, 200.0);
    let said = fingers(&mut f, &mut client);
    close(landed(&said).1, (1080.0, 600.0));
    hand.up(&mut f, 0);
}

/// The client hears where the finger is on its surface as that is now.
#[test]
fn a_window_that_moves_under_a_finger_is_counted_from_where_it_is() {
    let (mut f, mut client, _) = with_panel();
    let id = window_ids(&f)[0];
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 10.0);
    place_window(&mut f, id, 100.0, 50.0);
    hand.moves(&mut f, 0, 130.0, 70.0);
    let said = fingers(&mut f, &mut client);
    assert_eq!(moved(&said), (30.0, 20.0));
    // A second finger, on it as it is now.
    hand.down(&mut f, 1, 110.0, 60.0);
    hand.moves(&mut f, 0, 131.0, 70.0);
    let said = fingers(&mut f, &mut client);
    assert_eq!(landed(&said).1, (10.0, 10.0));
    assert_eq!(moved(&said), (31.0, 20.0));
    hand.up(&mut f, 0);
    hand.up(&mut f, 1);
    assert_at_rest(&f);
}

#[test]
fn a_turned_window_has_the_finger_where_it_shows_it() {
    let mut f = Fixture::new().expect("a fixture");
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let (mut client, window) = aware_of(&mut f, (200, 100));
    let id = window_ids(&f)[0];
    place_window(&mut f, id, 100.0, 100.0);
    let quarter = std::f64::consts::FRAC_PI_2;
    f.state_mut().fx_mut().set_rotation(id, quarter);
    let mut hand = Hand::new(PANEL);
    // The window's box at rest, but not where it is drawn.
    hand.down(&mut f, 0, 120.0, 150.0);
    hand.up(&mut f, 0);
    assert_eq!(fingers(&mut f, &mut client), []);
    hand.down(&mut f, 0, 200.0, 210.0);
    hand.moves(&mut f, 0, 215.5, 205.25);
    let said = fingers(&mut f, &mut client);
    let (surface, at) = landed(&said);
    assert_eq!(surface, on(window));
    close(at, (160.0, 50.0));
    close(moved(&said), (155.25, 34.5));
    // Off the window, held.
    hand.moves(&mut f, 0, 120.0, 150.0);
    close(moved(&fingers(&mut f, &mut client)), (100.0, 130.0));
    hand.up(&mut f, 0);
    assert_at_rest(&f);
}

#[test]
fn a_subsurface_and_its_parent_each_have_their_fingers() {
    let (mut f, mut client, window) = with_panel();
    let child = client.create_subsurface(window, (20, 16)).expect("a child");
    let contents = ShmContents::White {
        width: 16,
        height: 16,
    };
    (client.attach_subsurface_shm(child, contents)).expect("drawn");
    client.commit(window).expect("committed");
    f.roundtrip(&mut client).expect("a roundtrip");
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 24.0, 20.0);
    hand.down(&mut f, 1, 5.0, 6.0);
    hand.moves(&mut f, 0, 5.0, 6.0);
    let said = fingers(&mut f, &mut client);
    assert_eq!(
        said,
        [
            Down(0, Some(child.into()), 4.0, 4.0),
            Frame,
            Down(1, on(window), 5.0, 6.0),
            Frame,
            Motion(0, -15.0, -10.0),
            Frame,
        ]
    );
    hand.up(&mut f, 0);
    hand.up(&mut f, 1);
    assert_at_rest(&f);
}

#[test]
fn a_popup_and_a_panel_have_their_fingers() {
    let (mut f, mut client, window) = with_panel();
    let spec = PopupSpec::at((10, 10), (100, 50));
    let parent = PopupParent::Toplevel(window);
    let popup = client.create_popup(parent, spec).expect("a popup");
    client.commit_popup(popup).expect("committed");
    f.roundtrip(&mut client).expect("a roundtrip");
    let contents = ShmContents::SizedPattern {
        width: 100,
        height: 50,
    };
    client.ack_popup_and_attach(popup, contents).expect("drawn");
    let spec = LayerSpec::bottom_bar(30);
    let bar = client.create_layer_surface(&spec).expect("a bar");
    f.roundtrip(&mut client).expect("a roundtrip");
    client.ack_layer_and_attach(bar).expect("drawn");
    told(&mut f, &mut client);

    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 90.0, 50.0);
    hand.down(&mut f, 1, 400.0, 780.0);
    let said = fingers(&mut f, &mut client);
    assert_eq!(
        said,
        [
            Down(0, Some(popup.into()), 80.0, 40.0),
            Frame,
            Down(1, Some(bar.into()), 400.0, 10.0),
            Frame,
        ]
    );
    hand.up(&mut f, 1);
    hand.up(&mut f, 0);
    assert_eq!(fingers(&mut f, &mut client), [Up(1), Frame, Up(0), Frame]);
    assert_at_rest(&f);
}

/// A panel above a window has the finger; one that takes no input lets it through.
#[test]
fn what_is_above_and_takes_input_has_the_finger() {
    let (mut f, mut client, window) = with_panel();
    let mut bar = f.connect().expect("a client");
    f.roundtrip(&mut bar).expect("a roundtrip");
    bar.take_touch().expect("the fingers");
    let layer = LayerSpec::top_panel(Layer::Overlay, 30);
    let layer = bar.create_layer_surface(&layer).expect("a panel");
    f.roundtrip(&mut bar).expect("a roundtrip");
    bar.ack_layer_and_attach(layer).expect("drawn");
    told(&mut f, &mut bar);
    let id = window_ids(&f)[0];
    place_window(&mut f, id, 0.0, 0.0);
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 10.0);
    hand.up(&mut f, 0);
    assert_eq!(fingers(&mut f, &mut client), []);
    let said = fingers(&mut f, &mut bar);
    assert_eq!(landed(&said), (Some(layer.into()), (10.0, 10.0)));

    hand.down(&mut f, 0, 10.0, 40.0);
    hand.up(&mut f, 0);
    assert_eq!(landed(&fingers(&mut f, &mut client)).0, on(window));
    assert_eq!(fingers(&mut f, &mut bar), []);
}

#[test]
fn the_lock_has_the_fingers_alone_while_it_is_there() {
    let (mut f, mut client, window) = with_panel();
    let mut locker = lock(&mut f);
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 20.0);
    hand.moves(&mut f, 0, 11.0, 20.0);
    hand.up(&mut f, 0);
    assert_eq!(told(&mut f, &mut client).0, []);
    let said = fingers(&mut f, &mut locker);
    assert!(
        matches!(
            landed(&said),
            (Some(ClientSurface::Lock(_)), at) if at == (10.0, 20.0)
        ),
        "{said:?}"
    );
    assert_eq!(said.len(), 6);
    unlock(&mut f, &mut locker);
    hand.down(&mut f, 0, 10.0, 20.0);
    hand.up(&mut f, 0);
    assert_eq!(landed(&fingers(&mut f, &mut client)).0, on(window));
    assert_eq!(fingers(&mut f, &mut locker), []);
    assert_at_rest(&f);
}
