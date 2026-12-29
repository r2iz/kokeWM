// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: decorations against the headless fixture (m2-plan 5, stage 1, A7): the negotiation
//! over xdg-decoration and KDE's protocol (with and without the client's wish, and the
//! policy's choice), the frame that the window manager, the policy and the outputs see,
//! what each part of the decoration is, and what its parts do.

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_policy::contract::{ChangeReason, Event};
use wayland_client::backend::WaylandError;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1;

use crate::app::arrange::Batch;
use crate::app::focus::{FocusTarget, Hit};
use crate::app::policy::bridge::{Effect, Placement};
use crate::app::ui::emergency;
use crate::assert_census_eq;
use crate::config::{CONFIG_FILE, ModContext};
use crate::decor::{DecorationButton, Edge, Mode, Part};
use crate::elements::scene::SceneCursor;
use crate::input::OutputId;
use crate::testkit::client::{
    ClientError, ClientToplevel, CursorShape, DecorationMode, KdeDecorationMode, SeatEvent,
    ShmContents, TestClient,
};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fixture::{Fixture, FixtureError};
use crate::testkit::input_codes::BTN_LEFT;
use crate::wm::WindowId;
use crate::wm::ops::{WindowMode, WmOp};

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

/// The frame of a 64x48 window at the origin, decorated by kokeWM: 3 px of border all
/// round and a 25 px title bar (Wayfire's).
fn decorated_frame() -> Rect<f64, GlobalLogical> {
    rect(0.0, 0.0, 70.0, 79.0)
}

/// The frame of a 64x48 window at the origin that draws its own decorations.
fn own_frame() -> Rect<f64, GlobalLogical> {
    rect(0.0, 0.0, 64.0, 48.0)
}

/// Creates a toplevel whose client gets its xdg decoration and states `wish` before the
/// initial commit, and maps it (64x48, at the policy's first place: the origin).
fn map_decorated(
    fixture: &mut Fixture,
    client: &mut TestClient,
    wish: Option<DecorationMode>,
) -> ClientToplevel {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.decorate(toplevel, wish).expect("a decoration");
    map(fixture, client, toplevel);
    toplevel
}

/// Like [`map_decorated`], with KDE's server decoration and its `request`.
fn map_kde(
    fixture: &mut Fixture,
    client: &mut TestClient,
    request: Option<KdeDecorationMode>,
) -> ClientToplevel {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .kde_decorate(toplevel, request)
        .expect("a decoration");
    map(fixture, client, toplevel);
    toplevel
}

/// The initial commit, then the buffer on the configure.
fn map(fixture: &mut Fixture, client: &mut TestClient, toplevel: ClientToplevel) {
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("mapped");
    fixture.roundtrip(client).expect("a roundtrip");
}

/// Acknowledges the latest configure with a new buffer.
fn take_configure(fixture: &mut Fixture, client: &mut TestClient, toplevel: ClientToplevel) {
    client.ack_configure_and_attach(toplevel).expect("acked");
    fixture.roundtrip(client).expect("a roundtrip");
}

/// Acknowledges the latest configure with a new `width` x `height` buffer.
fn take_size(
    fixture: &mut Fixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    (width, height): (i32, i32),
) {
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("acked");
    fixture.roundtrip(client).expect("a roundtrip");
}

/// The cursors of the fake theme of [`the_decoration_shows_its_cursors`].
const CURSOR_NAMES: [&str; 6] = [
    "default",
    "n-resize",
    "se-resize",
    "w-resize",
    "grabbing",
    "text",
];

/// The name of the fake theme's cursor drawn on the fixture's output.
fn cursor_name(fixture: &mut Fixture) -> &'static str {
    let id = fixture.output_id();
    let Some(SceneCursor::Image(image)) = fixture.state_mut().scene_cursor(id) else {
        panic!("a cursor of the theme");
    };
    CURSOR_NAMES
        .into_iter()
        .find(|name| FakeCursorTheme::image(name, 24).pixels == image.pixels)
        .expect("a cursor of the fake theme")
}

/// How many times the policy was told that the user changed a window.
fn user_changes(fixture: &Fixture) -> usize {
    fixture
        .state()
        .policy_events()
        .iter()
        .filter(|e| {
            matches!(
                e,
                Event::WindowChanged {
                    reason: ChangeReason::Interactive,
                    ..
                }
            )
        })
        .count()
}

/// The only window.
fn only_window(fixture: &Fixture) -> WindowId {
    let ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
    assert_eq!(ids.len(), 1, "one window");
    ids[0]
}

/// The frame of the frontmost window, as the window manager and the policy see it.
fn front_frame(fixture: &Fixture) -> Rect<f64, GlobalLogical> {
    let world = fixture.state().windows().world();
    let front = world.stack[0];
    world
        .windows
        .iter()
        .find(|w| w.id == front)
        .expect("the front window")
        .rect
}

/// Where the frontmost window's geometry is drawn, and whether kokeWM decorates it.
fn front_scene(fixture: &Fixture) -> (Point<f64, GlobalLogical>, bool) {
    let snapshot = fixture.state().scene_snapshot();
    let front = &snapshot.windows[0];
    (front.loc, front.decoration.is_some())
}

/// What the policy answers about a new window: at the origin, in `decoration` mode.
fn placement(decoration: Mode) -> Placement {
    Placement {
        at: Point::new(0.0, 0.0),
        size: None,
        mode: WindowMode::Normal,
        focus: true,
        decoration,
        open: crate::app::transitions::TransitionChoice::Configured,
        group: None,
        tiled: crate::wm::ops::TiledEdges::NONE,
    }
}

#[test]
fn a_client_without_a_wish_draws_its_own_decorations() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");

    let toplevel = map_decorated(&mut fixture, &mut client, None);

    assert_eq!(client.decoration_modes(toplevel), [DecorationMode::Client]);
    assert_eq!(front_frame(&fixture), own_frame());
    assert_eq!(front_scene(&fixture), (Point::new(0.0, 0.0), false));
}

#[test]
fn a_client_that_asks_for_server_side_decorations_gets_them() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");

    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));

    assert_eq!(
        client.decoration_modes(toplevel),
        [DecorationMode::Server],
        "the initial configure carries it"
    );
    assert_eq!(front_frame(&fixture), decorated_frame());
    assert_eq!(
        front_scene(&fixture),
        (Point::new(3.0, 28.0), true),
        "the window inside its frame"
    );
}

/// A window its client unmaps (a null buffer) keeps who decorates it: the configure that
/// answers the unmapping commit (xdg-shell's initial configure again, from a state Smithay
/// reset) tells the decoration's mode again, and the window maps decorated.
#[test]
fn an_unmapped_window_keeps_its_decoration() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));

    client.unmap(toplevel).expect("unmapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.decoration_modes(toplevel).last(),
        Some(&DecorationMode::Server)
    );

    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), decorated_frame());
}

#[test]
fn a_client_that_asks_for_client_side_decorations_keeps_them() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");

    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Client));

    assert_eq!(client.decoration_modes(toplevel), [DecorationMode::Client]);
    assert_eq!(front_frame(&fixture), own_frame());
}

/// A client that changes its mind is answered at once; kokeWM draws the decoration from
/// the commit that takes the new mode on.
#[test]
fn a_client_that_withdraws_its_wish_gets_the_policys_choice() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));

    client.set_decoration_wish(toplevel, None).expect("unset");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.decoration_modes(toplevel),
        [DecorationMode::Server, DecorationMode::Client],
        "FloatingPolicy chose client-side decorations"
    );
    assert_eq!(
        front_frame(&fixture),
        decorated_frame(),
        "until the client takes the configure"
    );

    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), rect(0.0, 0.0, 64.0, 48.0));
    assert_eq!(front_scene(&fixture), (Point::new(0.0, 0.0), false));
}

/// A late answer of the policy (its placement after the initial configure) still decides
/// for a client without a wish.
#[test]
fn the_policys_choice_decides_for_a_client_without_a_wish() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, None);
    let id = only_window(&fixture);

    fixture.state_mut().place_new(id, placement(Mode::Server));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.decoration_modes(toplevel),
        [DecorationMode::Client, DecorationMode::Server]
    );

    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), decorated_frame());
}

#[test]
fn the_clients_wish_wins_over_the_policys_choice() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Client));
    let id = only_window(&fixture);

    fixture.state_mut().place_new(id, placement(Mode::Server));
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.decoration_modes(toplevel), [DecorationMode::Client]);
    assert_eq!(front_frame(&fixture), own_frame());
}

/// A client that speaks no decoration protocol draws its own: kokeWM cannot tell it to
/// stop, whatever the policy chose.
#[test]
fn a_client_without_a_decoration_protocol_is_never_decorated() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let id = only_window(&fixture);

    fixture.state_mut().place_new(id, placement(Mode::Server));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    if client.is_configured(toplevel) {
        take_configure(&mut fixture, &mut client, toplevel);
    }

    assert_eq!(front_frame(&fixture), own_frame());
    assert_eq!(front_scene(&fixture), (Point::new(0.0, 0.0), false));
}

#[test]
fn a_kde_client_without_a_request_gets_the_default_mode() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");

    let toplevel = map_kde(&mut fixture, &mut client, None);

    assert_eq!(client.kde_default_mode(), Some(KdeDecorationMode::Client));
    assert_eq!(client.kde_modes(toplevel), [KdeDecorationMode::Client]);
    assert_eq!(front_frame(&fixture), own_frame());
}

#[test]
fn a_kde_client_that_asks_for_server_side_decorations_gets_them() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");

    let toplevel = map_kde(&mut fixture, &mut client, Some(KdeDecorationMode::Server));

    assert_eq!(
        client.kde_modes(toplevel),
        [KdeDecorationMode::Client, KdeDecorationMode::Server],
        "the default on creation, then the request acknowledged"
    );
    assert_eq!(front_frame(&fixture), decorated_frame());
    assert_eq!(front_scene(&fixture), (Point::new(3.0, 28.0), true));
}

/// KDE's "none" (no decoration at all) is acknowledged as asked, and kokeWM draws none.
#[test]
fn a_kde_client_that_asks_for_no_decoration_gets_none() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");

    let toplevel = map_kde(&mut fixture, &mut client, Some(KdeDecorationMode::None));

    assert_eq!(
        client.kde_modes(toplevel),
        [KdeDecorationMode::Client, KdeDecorationMode::None]
    );
    assert_eq!(front_frame(&fixture), own_frame());
}

/// Released, KDE's decoration no longer speaks for the window: its client decorates it.
#[test]
fn a_released_kde_decoration_leaves_the_window_to_its_client() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_kde(&mut fixture, &mut client, Some(KdeDecorationMode::Server));

    client.kde_release(toplevel).expect("released");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.is_configured(toplevel), "configured without it");
    take_configure(&mut fixture, &mut client, toplevel);

    assert_eq!(front_frame(&fixture), own_frame());
}

/// Destroying its xdg decoration hands the window back to its client at its next commit
/// (xdg-decoration), whether that commit acknowledges the configure that tells the client
/// or not.
#[test]
fn a_destroyed_xdg_decoration_leaves_the_window_to_its_client() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    assert_eq!(front_frame(&fixture), decorated_frame());
    let configures = client.configures(toplevel).len();

    client.destroy_decoration(toplevel).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.configures(toplevel).len(),
        configures + 1,
        "configured without it"
    );
    assert_eq!(
        front_frame(&fixture),
        decorated_frame(),
        "until the next commit"
    );

    client
        .commit(toplevel)
        .expect("a commit without the configure");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(front_frame(&fixture), own_frame());
    assert_eq!(front_scene(&fixture), (Point::new(0.0, 0.0), false));

    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), own_frame(), "configured client-side");
}

/// A decoration destroyed before the first commit leaves nothing to decorate.
#[test]
fn a_decoration_destroyed_before_the_first_commit_decorates_nothing() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.destroy_decoration(toplevel).expect("destroyed");

    map(&mut fixture, &mut client, toplevel);

    assert_eq!(front_frame(&fixture), own_frame());
    assert_eq!(front_scene(&fixture), (Point::new(0.0, 0.0), false));
}

/// A new decoration made before the next commit that asks for server-side decorations keeps
/// the window decorated (xdg-decoration's exception), here before the first commit.
#[test]
fn a_decoration_made_again_before_the_commit_keeps_the_window_decorated() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.destroy_decoration(toplevel).expect("destroyed");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration again");

    map(&mut fixture, &mut client, toplevel);

    assert_eq!(client.decoration_modes(toplevel), [DecorationMode::Server]);
    assert_eq!(front_frame(&fixture), decorated_frame());
}

/// A decoration made again after the initial configure, before the first buffer, gets a
/// configure of its own even in the mode the window had: a v1 client attaches no buffer
/// before the first configure of its decoration.
#[test]
fn a_decoration_made_again_before_the_first_buffer_is_configured() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.decorate(toplevel, None).expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.decoration_modes(toplevel), [DecorationMode::Client]);

    client.destroy_decoration(toplevel).expect("destroyed");
    client.decorate(toplevel, None).expect("a decoration again");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.decoration_modes(toplevel),
        [DecorationMode::Client],
        "the new decoration is configured"
    );
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), own_frame());
}

/// The window's KDE decoration still speaks for it when its xdg one goes: decorated as the
/// policy chose, it stays decorated after the next commit.
#[test]
fn a_kde_decoration_keeps_the_window_decorated_when_its_xdg_one_goes() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.decorate(toplevel, None).expect("an xdg decoration");
    client
        .kde_decorate(toplevel, None)
        .expect("a KDE decoration");
    map(&mut fixture, &mut client, toplevel);
    let id = only_window(&fixture);
    fixture.state_mut().place_new(id, placement(Mode::Server));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), decorated_frame());

    client.destroy_decoration(toplevel).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(front_frame(&fixture), decorated_frame());
    assert_eq!(
        client.kde_modes(toplevel).last(),
        Some(&KdeDecorationMode::Server)
    );
}

/// A toplevel destroyed before its decoration is its client's error (`orphaned`); the
/// window goes with the client, and kokeWM serves the others.
#[test]
fn a_toplevel_destroyed_before_its_decoration_is_an_error() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let mut other = fixture.connect().expect("another client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    let _mapped = fixture.map_toplevel(&mut other).expect("a mapped toplevel");

    client.orphan_decoration(toplevel).expect("destroyed");
    match fixture.roundtrip(&mut client) {
        Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => {
            assert_eq!(
                e.code,
                zxdg_toplevel_decoration_v1::Error::Orphaned as u32,
                "{e}"
            );
            assert_eq!(e.object_interface, "zxdg_toplevel_decoration_v1", "{e}");
        }
        told => panic!("the client must get a protocol error: {told:?}"),
    }

    fixture.roundtrip(&mut other).expect("a roundtrip");
    assert_eq!(fixture.state().windows().iter().count(), 1, "the other's");
}

/// A client that destroys its decorated window as the protocol orders it (the decoration
/// first, then the toplevel and its surface, at once) has it go cleanly.
#[test]
fn a_decorated_window_goes_with_its_decoration() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));

    client.destroy_toplevel(toplevel).expect("destroyed");
    fixture.roundtrip(&mut client).expect("no protocol error");

    assert_eq!(fixture.state().windows().iter().count(), 0);
}

#[test]
fn the_kde_manager_advertises_the_configured_preference() {
    let dir = tempfile::tempdir().expect("a directory");
    std::fs::write(
        dir.path().join(CONFIG_FILE),
        "[decoration]\npreferred = \"server\"\n",
    )
    .expect("written");
    let mut fixture = Fixture::new().expect("a fixture");
    fixture
        .state_mut()
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    let mut client = fixture.connect().expect("a client");

    let toplevel = map_kde(&mut fixture, &mut client, None);

    assert_eq!(client.kde_default_mode(), Some(KdeDecorationMode::Server));
    assert_eq!(
        client.kde_modes(toplevel),
        [KdeDecorationMode::Server, KdeDecorationMode::Client],
        "the preference until the policy answered, then FloatingPolicy's choice"
    );
}

/// The frame is what the window manager places: a placement's size is the frame's, and
/// the client is asked for what is left inside it.
#[test]
fn a_place_moves_and_sizes_the_frame() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    let id = only_window(&fixture);

    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(100.0, 50.0, 200.0, 150.0))));
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.last_configure(toplevel).map(|c| c.size),
        Some((194, 119)),
        "200x150 less the border and the title bar"
    );
    assert_eq!(
        front_scene(&fixture),
        (Point::new(3.0, 28.0), true),
        "the place waits for the new size (app::arrange)"
    );

    take_size(&mut fixture, &mut client, toplevel, (194, 119));

    assert_eq!(front_frame(&fixture), rect(100.0, 50.0, 200.0, 150.0));
    assert_eq!(front_scene(&fixture), (Point::new(103.0, 78.0), true));
}

/// The fixture's two outputs: the left one at 1.5 (1280x800 logical at the origin), the
/// right one at 1 from x = 1280.
const LEFT: &str = "fixture-1";
const RIGHT: &str = "fixture-2";

/// The window's surface is where its geometry is in the frame: it enters the outputs that
/// it overlaps itself.
#[test]
fn a_decorated_surface_enters_the_outputs_its_geometry_overlaps() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    let id = only_window(&fixture);
    let move_frame = |fixture: &mut Fixture, client: &mut TestClient, x: f64| {
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, rect(x, 100.0, 70.0, 79.0))));
        fixture.roundtrip(client).expect("a roundtrip");
    };

    move_frame(&mut fixture, &mut client, 1210.0);
    assert_eq!(
        client.entered_output_names(toplevel),
        [LEFT],
        "the geometry from 1213 to 1277"
    );

    move_frame(&mut fixture, &mut client, 1214.0);
    assert_eq!(
        client.entered_output_names(toplevel),
        [LEFT, RIGHT],
        "the geometry from 1217 to 1281"
    );
}

#[test]
fn each_part_of_the_decoration_is_hit() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    let id = only_window(&fixture);
    let decoration = |part| Some(Hit::Decoration(id, part));

    let table = [
        ((8.0, 10.0), decoration(Part::TitleBar)),
        ((36.0, 26.0), decoration(Part::TitleBar)),
        (
            (56.0, 16.0),
            decoration(Part::Button(DecorationButton::Close)),
        ),
        (
            (36.0, 16.0),
            decoration(Part::Button(DecorationButton::Maximize)),
        ),
        (
            (16.0, 16.0),
            decoration(Part::Button(DecorationButton::Minimize)),
        ),
        ((36.0, 1.0), decoration(Part::Edge(Edge::Top))),
        ((0.5, 0.5), decoration(Part::Edge(Edge::TopLeft))),
        ((69.0, 78.0), decoration(Part::Edge(Edge::BottomRight))),
        ((1.0, 50.0), decoration(Part::Edge(Edge::Left))),
        ((80.0, 50.0), None),
    ];
    for ((x, y), hit) in table {
        assert_eq!(fixture.state().hit(Point::new(x, y)), hit, "at ({x}, {y})");
    }
    let Some(Hit::Surface { target, origin, .. }) = fixture.state().hit(Point::new(10.0, 40.0))
    else {
        panic!("the window's surface at (10, 40)");
    };
    assert_eq!(target, FocusTarget::Window(id));
    assert_eq!(origin, Point::new(3.0, 28.0));
}

#[test]
fn a_quarter_turn_moves_the_title_resize_band_and_close_button_with_the_frame() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let top = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    let id = only_window(&fixture);
    fixture
        .state_mut()
        .fx_mut()
        .set_rotation(id, std::f64::consts::FRAC_PI_2);

    // The 70 by 79 frame turns clockwise about (35, 39.5).
    for (x, y, part) in [
        (64.5, 12.5, Part::TitleBar),
        (73.5, 40.5, Part::Edge(Edge::Top)),
        (58.5, 60.5, Part::Button(DecorationButton::Close)),
    ] {
        assert_eq!(
            fixture.state().hit(Point::new(x, y)),
            Some(Hit::Decoration(id, part))
        );
    }
    fixture.drag((58.5, 60.5), (56.0, 16.0));
    fixture.roundtrip(&mut client).unwrap();
    assert!(!client.close_requested(top), "released at the old button");
    fixture.click(58.5, 60.5);
    fixture.roundtrip(&mut client).unwrap();
    assert!(client.close_requested(top));
}

#[test]
fn the_close_button_works_on_the_back_of_a_tilted_frame_but_not_edge_on() {
    use crate::fx::{Tilt, VisualState};

    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect().unwrap();
    let top = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    let id = only_window(&fixture);
    let visual = VisualState {
        tilt: Tilt::default().rotated(2.4, 0.25),
        ..VisualState::identity(decorated_frame())
    };
    let close = Point::new(56.0, 16.0);
    let shown = visual.projection().map(close).unwrap();
    fixture.state_mut().fx_mut().set_tilt(id, visual.tilt);
    assert_eq!(
        fixture.state().hit(shown),
        Some(Hit::Decoration(id, Part::Button(DecorationButton::Close)))
    );
    fixture.pointer_at(shown.x(), shown.y());
    fixture.button(BTN_LEFT, true);
    let edge = Tilt::default().rotated(std::f64::consts::FRAC_PI_2, 0.0);
    fixture.state_mut().fx_mut().set_tilt(id, edge);
    assert!(fixture.state().hit(close).is_none());
    assert!(fixture.state().hit(shown).is_none());
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).unwrap();
    assert!(!client.close_requested(top));

    fixture.state_mut().fx_mut().set_tilt(id, visual.tilt);
    fixture.click(shown.x(), shown.y());
    fixture.roundtrip(&mut client).unwrap();
    assert!(client.close_requested(top));
}

/// No client gets the pointer on the decoration; on the window, its client gets it at its
/// own coordinates.
#[test]
fn the_pointer_on_the_decoration_is_on_no_surface() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    client.take_seat_events();

    fixture.pointer_at(12.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        !client
            .seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::PointerEnter { .. })),
        "{:?}",
        client.seat_events()
    );

    fixture.pointer_at(10.0, 40.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.seat_events().first(),
        Some(&SeatEvent::PointerEnter {
            surface: Some(toplevel),
            x: 7.0,
            y: 12.0
        })
    );
}

#[test]
fn the_close_button_asks_the_window_to_close() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    client.take_seat_events();

    fixture.click(56.0, 16.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert!(client.close_requested(toplevel));
    assert!(
        !client
            .seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::Button { .. })),
        "the client does not see the click: {:?}",
        client.seat_events()
    );
}

/// A button acts when the press and the release are both on it.
#[test]
fn a_button_left_before_the_release_does_nothing() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));

    fixture.drag((56.0, 16.0), (26.0, 16.0));
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert!(!client.close_requested(toplevel));
}

#[test]
fn the_minimize_button_minimizes_the_window() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    // 64 px squeezes the three buttons: at 100 px they are discs.
    let id = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(0.0, 0.0, 106.0, 79.0))));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_size(&mut fixture, &mut client, toplevel, (100, 48));
    assert_eq!(front_frame(&fixture), rect(0.0, 0.0, 106.0, 79.0));

    fixture.click(35.0, 16.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let world = fixture.state().windows().world();
    assert!(world.windows[0].minimized);
    assert_eq!(world.focus, None, "the focus left it");
    assert!(fixture.state().scene_snapshot().windows.is_empty());
}

/// The maximize button maximizes the window (`app::arrange`): its frame fills the usable
/// area once the client takes the size inside it; pressed again (now at the right end of
/// the wider title bar), the window goes back to its own place and size. The policy is told
/// each time.
#[test]
fn the_maximize_button_maximizes_and_restores_the_window() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    let id = only_window(&fixture);

    fixture.click(36.0, 16.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let asked = client.last_configure(toplevel).expect("a configure");
    assert!(asked.maximized);
    assert_eq!(
        asked.size,
        (1280 - 6, 800 - 31),
        "the usable area less the decoration"
    );
    take_size(&mut fixture, &mut client, toplevel, asked.size);

    assert_eq!(
        fixture.state().windows().mode(id),
        Some(WindowMode::Maximized)
    );
    assert_eq!(front_frame(&fixture), rect(0.0, 0.0, 1280.0, 800.0));
    assert_eq!(front_scene(&fixture), (Point::new(3.0, 28.0), true));
    assert_eq!(user_changes(&fixture), 1);

    fixture.click(1280.0 - 45.0, 16.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let asked = client.last_configure(toplevel).expect("a configure");
    assert!(!asked.maximized);
    assert_eq!(asked.size, (64, 48));
    take_size(&mut fixture, &mut client, toplevel, asked.size);

    assert_eq!(fixture.state().windows().mode(id), Some(WindowMode::Normal));
    assert_eq!(front_frame(&fixture), decorated_frame());
    assert_eq!(user_changes(&fixture), 2);
}

/// judgment-log 129 (J-8934, J-8955): the maximize button is animated as its client's own
/// maximize request is, as the policy's rules of trigger `STATE` choose: with a crossfade
/// rule, that crossfade (the change F2 made, checked first); with none, as configured (at
/// once), the restore too. Each click takes one choice, for the window's size state.
#[test]
fn the_maximize_button_animates_as_the_state_rules_choose() {
    use std::time::Duration;

    use koke_policy::contract::{AnimationRule, AnimationSpec, AnimationTrigger, Effect as Fx};

    use crate::app::transitions::{Animation, AnimationEffect, TransitionChoice, TransitionTarget};

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    let id = only_window(&fixture);
    let taken_since =
        |fixture: &Fixture, seen: usize| fixture.state().transitions.taken()[seen..].to_vec();

    fixture
        .state_mut()
        .declare_animation_rules(vec![AnimationRule {
            trigger: AnimationTrigger::State,
            window_match: None,
            spec: AnimationSpec {
                effect: Fx::Crossfade,
                duration_ms: 300,
                curve: None,
                params: None,
                user_effect: None,
            },
        }]);
    let seen = fixture.state().transitions.taken().len();
    fixture.click(36.0, 16.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let taken = taken_since(&fixture, seen);
    assert!(
        matches!(
            &taken[..],
            [(
                TransitionTarget::Resize(w),
                TransitionChoice::Declared(Animation {
                    effect: AnimationEffect::Crossfade,
                    duration,
                    ..
                })
            )] if *w == id && *duration == Duration::from_millis(300)
        ),
        "the STATE rule's crossfade: {taken:?}"
    );
    let asked = client.last_configure(toplevel).expect("a configure");
    assert!(asked.maximized);
    take_size(&mut fixture, &mut client, toplevel, asked.size);
    assert_eq!(
        fixture.state().windows().mode(id),
        Some(WindowMode::Maximized)
    );

    fixture.state_mut().declare_animation_rules(Vec::new());
    let seen = fixture.state().transitions.taken().len();
    fixture.click(1280.0 - 45.0, 16.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        taken_since(&fixture, seen),
        [(TransitionTarget::Resize(id), TransitionChoice::Configured)],
        "no rule of trigger STATE: as configured (at once)"
    );
    let asked = client.last_configure(toplevel).expect("a configure");
    assert!(!asked.maximized);
    take_size(&mut fixture, &mut client, toplevel, asked.size);
    assert_eq!(fixture.state().windows().mode(id), Some(WindowMode::Normal));
}

/// A drag on the title bar moves the frame with the pointer (`app::interactive`); a drag on
/// the border resizes it: the client is asked for the size inside the new frame, and the
/// frame keeps the edges the drag does not move. The client sees none of the presses.
#[test]
fn a_drag_on_the_title_bar_moves_and_on_the_border_resizes() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    client.take_seat_events();

    fixture.drag((8.0, 10.0), (108.0, 60.0));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(front_frame(&fixture), rect(100.0, 50.0, 70.0, 79.0));
    assert_eq!(front_scene(&fixture), (Point::new(103.0, 78.0), true));

    // The bottom-right corner, 20 px right and 10 down.
    fixture.drag((169.0, 128.0), (189.0, 138.0));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let asked = client.last_configure(toplevel).expect("a configure");
    assert_eq!(asked.size, (84, 58));
    assert!(!client.is_resizing(toplevel), "the drag ended");
    take_size(&mut fixture, &mut client, toplevel, asked.size);
    assert_eq!(front_frame(&fixture), rect(100.0, 50.0, 90.0, 89.0));

    // The top edge, 10 px up: the bottom edge stays.
    fixture.drag((146.0, 51.0), (146.0, 41.0));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let asked = client.last_configure(toplevel).expect("a configure");
    assert_eq!(asked.size, (84, 68));
    take_size(&mut fixture, &mut client, toplevel, asked.size);
    assert_eq!(front_frame(&fixture), rect(100.0, 40.0, 90.0, 99.0));
    assert_eq!(front_scene(&fixture), (Point::new(103.0, 68.0), true));

    assert!(
        !client
            .seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::Button { .. })),
        "{:?}",
        client.seat_events()
    );
}

/// The decoration shows kokeWM's cursor (m2-plan 3.29): a resize arrow on each edge and
/// corner of the border, the arrow on the title bar; a move shows a closed hand until the
/// drop; on the window, what its client asks for.
#[test]
fn the_decoration_shows_its_cursors() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&CURSOR_NAMES)), 24);
    let mut client = fixture.connect().expect("a client");
    map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    let text_on_window = |fixture: &mut Fixture, client: &mut TestClient, at: (f64, f64)| {
        fixture.pointer_at(at.0, at.1);
        fixture.roundtrip(client).expect("a roundtrip");
        client
            .set_cursor_shape(CursorShape::Text)
            .expect("a shape request");
        fixture.roundtrip(client).expect("a roundtrip");
        cursor_name(fixture)
    };

    assert_eq!(
        text_on_window(&mut fixture, &mut client, (10.0, 40.0)),
        "text"
    );
    for (at, name) in [
        ((36.0, 1.0), "n-resize"),
        ((69.0, 78.0), "se-resize"),
        ((1.0, 50.0), "w-resize"),
        ((56.0, 16.0), "default"),
        ((8.0, 10.0), "default"),
    ] {
        fixture.pointer_at(at.0, at.1);
        assert_eq!(cursor_name(&mut fixture), name, "at {at:?}");
    }
    fixture.button(BTN_LEFT, true);
    fixture.pointer_at(112.0, 60.0);
    assert_eq!(cursor_name(&mut fixture), "grabbing");
    fixture.button(BTN_LEFT, false);
    assert_eq!(
        cursor_name(&mut fixture),
        "default",
        "on the moved title bar"
    );
    assert_eq!(
        text_on_window(&mut fixture, &mut client, (110.0, 90.0)),
        "text"
    );
}

/// The focused window's decoration has the focused colors; a click elsewhere moves them
/// and draws again at once.
#[test]
fn the_decoration_shows_the_focus() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    // The emergency frame's fill: #222222AA focused, #333333DD not (m4-plan E7).
    let focused = |fixture: &Fixture| -> Vec<bool> {
        let state = fixture.state();
        state
            .scene_snapshot()
            .windows
            .iter()
            .map(|w| {
                let id = state.window_of_window(&w.window).expect("a window");
                let revision = state.decoration_revision(id).expect("decorated");
                revision.scene().items().iter().any(|item| {
                    item.node == emergency::nodes::FRAME
                        && item.paint
                            == koke_ui::Paint::Fill(koke_ui::Fill::Solid(koke_ui::Color(
                                0x2222_22AA,
                            )))
                })
            })
            .collect()
    };
    assert_eq!(focused(&fixture), [true, false], "front to back");
    fixture.state_mut().take_redraw();

    // The back window's frame is at the origin, the front one's at (32, 32): this is the
    // back one's title bar.
    fixture.click(8.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(focused(&fixture), [true, false], "raised and focused");
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .iteration_damage()
            .is_some()
    );
}

#[test]
fn decorated_windows_leave_nothing_behind() {
    let mut fixture = Fixture::new().expect("a fixture");
    let base = fixture.census();
    let mut client = fixture.connect().expect("a client");
    let xdg = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    let kde = map_kde(&mut fixture, &mut client, Some(KdeDecorationMode::Server));
    fixture.click(8.0, 10.0);
    client.destroy_toplevel(xdg).expect("destroyed");
    client.destroy_toplevel(kde).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    fixture.settle(&mut [&mut client]).expect("settled");

    fixture.disconnect(client).expect("disconnected");

    assert_census_eq!(base, fixture.census());
}

/// A fullscreen window has no decoration: it covers the output.
#[test]
fn a_fullscreen_window_is_not_decorated() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));

    client.set_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);

    assert_eq!(
        client.last_configure(toplevel).map(|c| c.size),
        Some((1280, 800))
    );
    assert_eq!(front_scene(&fixture), (Point::new(0.0, 0.0), false));
    assert_eq!(front_frame(&fixture).origin(), Point::new(0.0, 0.0));
}

/// The paints of window `id`'s decoration (its emergency frame) at rest, back to front.
fn paints(fixture: &Fixture, id: WindowId) -> Vec<(koke_ui::NodeId, koke_ui::Paint)> {
    let revision = fixture
        .state()
        .decoration_revision(id)
        .expect("kokeWM's emergency frame");
    revision
        .scene()
        .items()
        .iter()
        .map(|item| (item.node, item.paint.clone()))
        .collect()
}

fn shadows(paints: &[(koke_ui::NodeId, koke_ui::Paint)]) -> Vec<koke_ui::Shadow> {
    paints
        .iter()
        .filter_map(|(_, paint)| match paint {
            koke_ui::Paint::Shadow(shadow) => Some(*shadow),
            _ => None,
        })
        .collect()
}

/// m4-plan E6 (Wayfire's winshadows), as the emergency frame casts it (m6-plan U6): a window
/// kokeWM decorates casts a `#00000070` shadow of radius 60 (three standard deviations of its
/// blur), 5 px lower than its frame, which reaches that far for the outputs and a pixel more.
/// m4-plan E7: the frame is translucent (what is under it shows), and each button is a disc
/// in its ring with its glyph.
#[test]
fn a_decorated_window_casts_a_shadow_and_its_translucent_frame_shows_what_is_under_it() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    assert_eq!(front_frame(&fixture), decorated_frame());
    let id = only_window(&fixture);

    let paints = paints(&fixture, id);
    assert_eq!(
        shadows(&paints),
        [koke_ui::Shadow {
            color: koke_ui::Color(0x0000_0070),
            radius: 60.0,
            offset_x: 0.0,
            offset_y: 5.0,
            spread: 0.0,
            blend: Some(koke_ui::Blend::Normal),
        }]
    );
    let window = fixture
        .state()
        .windows()
        .get(id)
        .expect("the window")
        .window()
        .clone();
    assert_eq!(fixture.state().shadow_reach(id, &window), 60.0 + 5.0 + 1.0);
    for (node, paint) in &paints {
        if let koke_ui::Paint::Fill(koke_ui::Fill::Solid(color)) = paint {
            assert!(color.rgba()[3] < 0xFF, "{node:?} is translucent: {color:?}");
        }
    }
    for button in [
        emergency::nodes::MINIMIZE,
        emergency::nodes::MAXIMIZE,
        emergency::nodes::CLOSE,
    ] {
        let of: Vec<_> = paints.iter().filter(|(n, _)| *n == button).collect();
        assert!(
            matches!(
                of[..],
                [
                    (_, koke_ui::Paint::Fill(_)),
                    (_, koke_ui::Paint::Border { .. }),
                    (_, koke_ui::Paint::Icon { .. })
                ]
            ),
            "{button:?}: {of:?}"
        );
    }
}

/// m4-plan E6: a maximized window floats no more, and a window that decorates itself is not
/// decorated by kokeWM (Wayfire's `include_undecorated_views = false`): neither casts a
/// shadow.
#[test]
fn a_maximized_window_and_a_window_that_decorates_itself_cast_no_shadow() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    map_decorated(&mut fixture, &mut client, Some(DecorationMode::Client));
    let own = only_window(&fixture);
    assert!(fixture.state().decoration_revision(own).is_none());
    let window = fixture
        .state()
        .windows()
        .get(own)
        .expect("a window")
        .window()
        .clone();
    assert_eq!(fixture.state().shadow_reach(own, &window), 0.0);

    let mut other = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut other, Some(DecorationMode::Server));
    let id = fixture.state().windows().focus().expect("the new window");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Maximized)));
    fixture.roundtrip(&mut other).expect("a roundtrip");
    let asked = other.last_configure(toplevel).expect("a configure");
    take_size(&mut fixture, &mut other, toplevel, asked.size);

    let paints = paints(&fixture, id);
    assert!(shadows(&paints).is_empty(), "{paints:?}");
    let window = fixture
        .state()
        .windows()
        .get(id)
        .expect("a window")
        .window()
        .clone();
    assert_eq!(fixture.state().shadow_reach(id, &window), 0.0);
    assert_eq!(
        paints
            .iter()
            .filter(|(_, p)| matches!(p, koke_ui::Paint::Icon { .. }))
            .count(),
        3,
        "the three buttons, the restore one among them"
    );
}

/// m4-plan E6: a shadow that reaches another output is drawn there: the window's scene
/// includes it on both, though its frame is on one.
#[test]
fn a_shadow_is_drawn_on_the_output_it_reaches() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    let id = only_window(&fixture);
    // The frame ends 20 px left of the right output.
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(1190.0, 100.0, 70.0, 79.0))));
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let right = fixture.output_ids()[1];
    let scene = fixture.state_mut().scene_for(right);
    assert_eq!(
        scene.windows.len(),
        1,
        "the shadow reaches it: {:?}",
        fixture.state().windows().rect(id)
    );
}

/// A fixture whose configuration in `dir` is `text`.
fn configured(dir: &std::path::Path, text: &str) -> Fixture {
    std::fs::write(dir.join(CONFIG_FILE), text).expect("written");
    let mut fixture = Fixture::new().expect("a fixture");
    fixture
        .state_mut()
        .start_config(Some(dir.to_owned()), ModContext::Tty);
    fixture
}

const FORCED_SERVER: &str = "[decoration]\npreferred = \"server\"\nforce = true\n";

const FORCED_CLIENT: &str = "[decoration]\npreferred = \"client\"\nforce = true\n";

/// Writes `text` as the configuration in `dir` and reloads it.
fn reload(fixture: &mut Fixture, client: &mut TestClient, dir: &std::path::Path, text: &str) {
    std::fs::write(dir.join(CONFIG_FILE), text).expect("written");
    fixture.state_mut().reload_config().expect("reloaded");
    fixture.roundtrip(client).expect("a roundtrip");
}

/// `[decoration] force`: an xdg client's wish for client-side decorations gives way to the
/// preference (xdg-decoration lets the compositor enforce a mode), and the policy's choice
/// too.
#[test]
fn a_forced_preference_decorates_a_client_that_wishes_to_decorate_itself() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut fixture = configured(dir.path(), FORCED_SERVER);
    let mut client = fixture.connect().expect("a client");

    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Client));

    assert_eq!(client.decoration_modes(toplevel), [DecorationMode::Server]);
    assert_eq!(front_frame(&fixture), decorated_frame());
    assert_eq!(front_scene(&fixture), (Point::new(3.0, 28.0), true));
}

/// A KDE client's request for client-side decorations (or none) is answered with the forced
/// mode once, not echoed; asking again is not answered, so that a client that asks back
/// whenever it is told the other mode (GTK 3) does not loop.
#[test]
fn a_forced_preference_answers_a_kde_request_once_with_the_forced_mode() {
    for request in [KdeDecorationMode::Client, KdeDecorationMode::None] {
        let dir = tempfile::tempdir().expect("a directory");
        let mut fixture = configured(dir.path(), FORCED_SERVER);
        let mut client = fixture.connect().expect("a client");

        let toplevel = map_kde(&mut fixture, &mut client, Some(request));
        assert_eq!(
            client.kde_modes(toplevel),
            [KdeDecorationMode::Server],
            "{request:?}: the forced mode on creation, the request not echoed"
        );
        assert_eq!(front_frame(&fixture), decorated_frame(), "{request:?}");

        client.kde_request(toplevel, request).expect("asked again");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            client.kde_modes(toplevel),
            [KdeDecorationMode::Server],
            "{request:?}: asking again is not answered"
        );
    }
}

/// A client that speaks no decoration protocol is not decorated even when the preference
/// is forced: kokeWM cannot tell it to stop drawing its own.
#[test]
fn a_forced_preference_leaves_a_client_without_a_decoration_protocol_alone() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut fixture = configured(dir.path(), FORCED_SERVER);
    let mut client = fixture.connect().expect("a client");
    let _toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");

    assert_eq!(front_frame(&fixture), own_frame());
    assert_eq!(front_scene(&fixture), (Point::new(0.0, 0.0), false));
}

/// A reload that forces the preference renegotiates the windows there are, and one that
/// stops forcing it gives an xdg client back its own wish.
#[test]
fn a_reload_of_the_forced_preference_renegotiates_an_xdg_window() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut fixture = configured(dir.path(), "");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Client));
    assert_eq!(front_frame(&fixture), own_frame());

    reload(&mut fixture, &mut client, dir.path(), FORCED_SERVER);
    assert_eq!(
        client.decoration_modes(toplevel),
        [DecorationMode::Client, DecorationMode::Server]
    );
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), decorated_frame());

    reload(&mut fixture, &mut client, dir.path(), "");
    assert_eq!(
        client.decoration_modes(toplevel),
        [
            DecorationMode::Client,
            DecorationMode::Server,
            DecorationMode::Client
        ]
    );
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), own_frame());
}

/// The same for a KDE client: forced, it is told the forced mode; no longer forced, the
/// mode it asked for (KDE's "none" kept as asked).
#[test]
fn a_reload_of_the_forced_preference_renegotiates_a_kde_window() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut fixture = configured(dir.path(), "");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_kde(&mut fixture, &mut client, Some(KdeDecorationMode::None));
    assert_eq!(
        client.kde_modes(toplevel),
        [KdeDecorationMode::Client, KdeDecorationMode::None]
    );

    reload(&mut fixture, &mut client, dir.path(), FORCED_SERVER);
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(
        client.kde_modes(toplevel),
        [
            KdeDecorationMode::Client,
            KdeDecorationMode::None,
            KdeDecorationMode::Server
        ]
    );
    assert_eq!(front_frame(&fixture), decorated_frame());

    reload(&mut fixture, &mut client, dir.path(), "");
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(
        client.kde_modes(toplevel),
        [
            KdeDecorationMode::Client,
            KdeDecorationMode::None,
            KdeDecorationMode::Server,
            KdeDecorationMode::None
        ]
    );
    assert_eq!(front_frame(&fixture), own_frame());
}

/// A reload that changes nothing of `[decoration]` configures no window.
#[test]
fn a_reload_that_keeps_the_decoration_configures_no_window() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut fixture = configured(dir.path(), FORCED_SERVER);
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Client));
    let configures = client.configures(toplevel).len();

    reload(
        &mut fixture,
        &mut client,
        dir.path(),
        &format!("{FORCED_SERVER}[cursor]\nsize = 32\n"),
    );

    assert_eq!(client.configures(toplevel).len(), configures);
}

/// A maximized window that the reload decorates is asked for the usable area less the
/// decoration, and one it no longer decorates for the whole of it: its frame keeps filling
/// the usable area.
#[test]
fn a_reload_of_the_forced_preference_keeps_a_maximized_frame_in_the_usable_area() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut fixture = configured(dir.path(), "");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Client));
    let id = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Maximized)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let asked = client.last_configure(toplevel).expect("a configure");
    take_size(&mut fixture, &mut client, toplevel, asked.size);
    assert_eq!(front_frame(&fixture), rect(0.0, 0.0, 1280.0, 800.0));

    reload(&mut fixture, &mut client, dir.path(), FORCED_SERVER);
    assert_eq!(
        client.last_configure(toplevel).expect("a configure").size,
        (1280 - 6, 800 - 31),
        "the first configure asks for the size inside the decoration"
    );
    let asked = settle(&mut fixture, &mut client, toplevel);
    assert_eq!(asked, Some((1280 - 6, 800 - 31)));
    assert_eq!(front_frame(&fixture), rect(0.0, 0.0, 1280.0, 800.0));
    assert_eq!(front_scene(&fixture), (Point::new(3.0, 28.0), true));

    reload(&mut fixture, &mut client, dir.path(), "");
    assert_eq!(
        client.last_configure(toplevel).expect("a configure").size,
        (1280, 800)
    );
    let asked = settle(&mut fixture, &mut client, toplevel);
    assert_eq!(asked, Some((1280, 800)));
    assert_eq!(front_frame(&fixture), rect(0.0, 0.0, 1280.0, 800.0));
}

/// Takes each configure as it comes, at the size it asks for (a buffer of the client's
/// own size when it leaves the size to the client), until none is left; at most four. The
/// last size asked for, if any.
fn settle(
    fixture: &mut Fixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
) -> Option<(i32, i32)> {
    let mut asked = None;
    for _ in 0..4 {
        if !client.is_configured(toplevel) {
            break;
        }
        let size = client.last_configure(toplevel).expect("a configure").size;
        if size.0 > 0 && size.1 > 0 {
            take_size(fixture, client, toplevel, size);
        } else {
            take_configure(fixture, client, toplevel);
        }
        asked = Some(size);
    }
    assert!(!client.is_configured(toplevel), "the configures settle");
    asked
}

/// A reload while a maximize waits for its client asks for the maximized size inside the new
/// decoration, not for the size the window has now.
#[test]
fn a_reload_while_a_maximize_waits_asks_for_the_maximized_size() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut fixture = configured(dir.path(), "");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Client));
    let id = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Maximized)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.last_configure(toplevel).expect("a configure").size,
        (1280, 800)
    );

    reload(&mut fixture, &mut client, dir.path(), FORCED_SERVER);
    let asked = client.last_configure(toplevel).expect("a configure");
    assert!(asked.maximized);
    assert_eq!(asked.size, (1280 - 6, 800 - 31));
    settle(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), rect(0.0, 0.0, 1280.0, 800.0));
    assert_eq!(front_scene(&fixture), (Point::new(3.0, 28.0), true));
}

/// A client with both decorations, KDE's asking for none and xdg's for server-side ones:
/// while the preference is not forced, KDE's is told nothing past the acknowledgement of
/// its request (as before `force`); forced client-side, the window loses its frame and KDE's
/// "none" stands; when the force goes, the frame comes back and KDE's is told the mode the
/// window is decorated in.
#[test]
fn a_kde_decoration_is_told_the_mode_its_window_is_decorated_in_when_the_force_goes() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut fixture = configured(dir.path(), "");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .kde_decorate(toplevel, Some(KdeDecorationMode::None))
        .expect("a KDE decoration");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("an xdg decoration");
    map(&mut fixture, &mut client, toplevel);
    settle(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), decorated_frame());
    assert_eq!(
        client.kde_modes(toplevel),
        [KdeDecorationMode::Client, KdeDecorationMode::None],
        "no word past the acknowledgement while nothing is forced"
    );

    reload(&mut fixture, &mut client, dir.path(), FORCED_CLIENT);
    settle(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), own_frame());
    assert_eq!(
        client.kde_modes(toplevel),
        [KdeDecorationMode::Client, KdeDecorationMode::None],
        "its none is client-side already"
    );

    reload(&mut fixture, &mut client, dir.path(), "");
    settle(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), decorated_frame());
    assert_eq!(
        client.kde_modes(toplevel),
        [
            KdeDecorationMode::Client,
            KdeDecorationMode::None,
            KdeDecorationMode::Server
        ]
    );
}

/// The left half of the 1280x800 output.
fn left_half() -> Rect<f64, GlobalLogical> {
    rect(0.0, 0.0, 640.0, 800.0)
}

/// Snaps the only window to the left half (`app::arrange::snap_to`, as a move's drop in a
/// snap zone does), without taking the configure.
fn snap_left(fixture: &mut Fixture) {
    let id = only_window(fixture);
    let restore = fixture.state().windows().rect(id).expect("a rect");
    let state = fixture.state_mut();
    let mut batch = Batch::default();
    state.snap_to(
        id,
        left_half(),
        (OutputId(0), rect(0.0, 0.0, 1280.0, 800.0)),
        restore,
        &mut batch,
    );
    state.commit_batch(batch);
}

/// A snapped window keeps filling its snap when a reload forces the decoration either way:
/// the configure that switches the mode asks for what the new decoration leaves inside the
/// snap, and the window stays tiled.
#[test]
fn a_reload_of_the_forced_preference_keeps_a_snapped_frame_in_its_snap() {
    for (wish, forced, inside_before, inside_after, decorated) in [
        (
            DecorationMode::Client,
            FORCED_SERVER,
            (640, 800),
            (634, 769),
            true,
        ),
        (
            DecorationMode::Server,
            FORCED_CLIENT,
            (634, 769),
            (640, 800),
            false,
        ),
    ] {
        let dir = tempfile::tempdir().expect("a directory");
        let mut fixture = configured(dir.path(), "");
        let mut client = fixture.connect().expect("a client");
        let toplevel = map_decorated(&mut fixture, &mut client, Some(wish));
        snap_left(&mut fixture);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            settle(&mut fixture, &mut client, toplevel),
            Some(inside_before),
            "{wish:?}"
        );
        assert_eq!(front_frame(&fixture), left_half(), "{wish:?}");

        reload(&mut fixture, &mut client, dir.path(), forced);
        assert_eq!(
            client.last_configure(toplevel).expect("a configure").size,
            inside_after,
            "{wish:?}: the first configure"
        );
        assert_eq!(
            client.tiled(toplevel),
            [true, false, true, true],
            "{wish:?}"
        );
        settle(&mut fixture, &mut client, toplevel);
        assert_eq!(front_frame(&fixture), left_half(), "{wish:?}");
        assert_eq!(front_scene(&fixture).1, decorated, "{wish:?}");
    }
}

/// A reload before the client took its snap asks for the snap less the new decoration.
#[test]
fn a_reload_while_a_snap_waits_asks_for_the_snap_inside_the_new_decoration() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut fixture = configured(dir.path(), "");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Client));
    snap_left(&mut fixture);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.last_configure(toplevel).expect("a configure").size,
        (640, 800)
    );

    reload(&mut fixture, &mut client, dir.path(), FORCED_SERVER);
    assert_eq!(
        client.last_configure(toplevel).expect("a configure").size,
        (634, 769)
    );
    settle(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), left_half());
    assert_eq!(front_scene(&fixture), (Point::new(3.0, 28.0), true));
}

/// A reload that keeps forcing but changes the mode switches the window over.
#[test]
fn a_reload_from_one_forced_mode_to_the_other_switches_the_window() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut fixture = configured(dir.path(), FORCED_SERVER);
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Server));
    assert_eq!(front_frame(&fixture), decorated_frame());

    reload(&mut fixture, &mut client, dir.path(), FORCED_CLIENT);
    settle(&mut fixture, &mut client, toplevel);

    assert_eq!(
        client.decoration_modes(toplevel),
        [DecorationMode::Server, DecorationMode::Client]
    );
    assert_eq!(front_frame(&fixture), own_frame());
}

/// Under a forced preference, a KDE client that changes its request is told nothing new:
/// it was told the mode it is decorated in. When the force goes, it is told its last
/// request.
#[test]
fn a_kde_client_that_changes_its_request_under_force_is_told_nothing_new() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut fixture = configured(dir.path(), FORCED_SERVER);
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_kde(&mut fixture, &mut client, Some(KdeDecorationMode::Client));

    for request in [
        KdeDecorationMode::None,
        KdeDecorationMode::Server,
        KdeDecorationMode::Client,
    ] {
        client.kde_request(toplevel, request).expect("asked");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            client.kde_modes(toplevel),
            [KdeDecorationMode::Server],
            "{request:?}"
        );
        assert_eq!(front_frame(&fixture), decorated_frame(), "{request:?}");
    }

    reload(&mut fixture, &mut client, dir.path(), "");
    settle(&mut fixture, &mut client, toplevel);
    assert_eq!(
        client.kde_modes(toplevel),
        [KdeDecorationMode::Server, KdeDecorationMode::Client]
    );
    assert_eq!(front_frame(&fixture), own_frame());
}

/// A client that destroys its xdg decoration under a forced preference decorates itself
/// from its next commit: it speaks no decoration protocol for the window any more.
#[test]
fn a_destroyed_xdg_decoration_under_force_leaves_the_window_to_its_client() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut fixture = configured(dir.path(), FORCED_SERVER);
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Client));
    assert_eq!(front_frame(&fixture), decorated_frame());

    client.destroy_decoration(toplevel).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(front_frame(&fixture), own_frame());

    settle(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), own_frame());
}

/// A fullscreen window is not decorated when a reload forces server-side decorations; it
/// is when it leaves fullscreen, back in the frame it had (`app::arrange`'s restore).
#[test]
fn a_reload_while_fullscreen_decorates_the_window_when_it_leaves_fullscreen() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut fixture = configured(dir.path(), "");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client, Some(DecorationMode::Client));
    let id = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Fullscreen)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    settle(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), rect(0.0, 0.0, 1280.0, 800.0));

    reload(&mut fixture, &mut client, dir.path(), FORCED_SERVER);
    settle(&mut fixture, &mut client, toplevel);
    assert_eq!(front_frame(&fixture), rect(0.0, 0.0, 1280.0, 800.0));
    assert!(!front_scene(&fixture).1, "no decoration while fullscreen");

    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Normal)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        settle(&mut fixture, &mut client, toplevel),
        Some((64 - 6, 48 - 31)),
        "the frame it had before fullscreen, less the decoration"
    );
    assert_eq!(front_frame(&fixture).size(), own_frame().size());
    assert!(front_scene(&fixture).1);
}
