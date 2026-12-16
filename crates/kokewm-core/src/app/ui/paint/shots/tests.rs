// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 of a window screenshot's look (judgment-log 149.5): its pieces keep the shapes' shadows
//! a share cuts (unless the shot asks for none) and a text's shadow either way; a glass is its
//! tint and a shader fill draws nothing; they are made of the revision the window shows now,
//! where a minimized window rests; a client's own decoration and a fullscreen window are not
//! dressed, nor a decoration that draws nothing; each shot has text holders of its own, which
//! go when it ends; and how many of its lookups drew nothing yet: a title, a text's shadow, a
//! declared image not up, an app icon whose lookup has not answered (not one that has none,
//! nor a window without a worker to answer), none for a title the screen shows already.

use std::sync::Arc;
use std::time::Duration;

use koke_geom::Scale120;
use koke_policy::contract::DeclareImage;
use koke_ui::{Color, Fill, Gradient, NodeId, Part, Shadow, Stop, Style, TextShadow};

use super::ShotPieces;
use crate::app::policy::images::ImageKey;
use crate::app::ui::paint::captures::{ShareSpot, Undressed};
use crate::app::ui::paint::cards::CardPieces;
use crate::app::ui::paint::decorations::UiShows;
use crate::app::ui::paint::testing::window_draw::{
    Draw, SIZE, app_icon_node, dark_shadow, framed_bar, framed_in, glass_bar, kinds, shader_bar,
    title_node,
};
use crate::app::ui::paint::testing::{decoration_for, decoration_with};
use crate::app::ui::text_cache::ShotViewer;
use crate::app::window_layers::bent::testing::{framed_casting, framed_looking, ssd};
use crate::elements::scene::tree_origin_at;
use crate::elements::ui::{UiElementKey, UiPiece};
use crate::icons::worker::IconWorker;
use crate::icons::{IconBitmap, IconSize, ProtocolIcon, ProtocolIconBuffer};
use crate::testkit::client::{ClientToplevel, DecorationMode, ShmContents, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::RecordingTexture;
use crate::wm::WindowId;

const RED: Color = Color(0xFF00_00FF);

fn viewer(shot: u64, shadows: bool) -> ShotViewer {
    ShotViewer { shot, shadows }
}

/// The id of the first band of `window`'s title's `part` (its glyphs, or a shadow of it).
fn title_part(
    draw: &mut Draw,
    window: WindowId,
    part: Part,
) -> smithay::backend::renderer::element::Id {
    draw.paint.element_id(UiElementKey {
        window,
        node: NodeId(3),
        part,
        piece: 0,
    })
}

fn has_plane(
    pieces: &[UiPiece<RecordingTexture>],
    id: &smithay::backend::renderer::element::Id,
) -> bool {
    pieces
        .iter()
        .any(|p| matches!(p, UiPiece::Plane { id: plane, .. } if plane == id))
}

/// Makes `make` until `done` holds of what it made, a loop of the draw path's own after each
/// (the text worker's answers taken, the uploads gone up; at most 10 000 rounds of 1 ms, as
/// the decorations' rig settles); what it made last.
fn settled<R>(
    draw: &mut Draw,
    mut make: impl FnMut(&mut Draw) -> R,
    done: impl Fn(&R) -> bool,
) -> R {
    for _ in 0..10_000 {
        let made = make(draw);
        if done(&made) {
            return made;
        }
        draw.run();
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the draw path did not settle");
}

/// The spot of `window`'s shares and shots at 1.0.
fn spot(fixture: &Fixture, window: WindowId) -> ShareSpot {
    fixture
        .state()
        .share_spot(window, Scale120::ONE)
        .expect("a spot")
}

/// A frame of red casting a dark shadow, its bar titled `title` (node 3), the title casting a
/// shadow of its own.
fn shadowed(title: &str) -> crate::app::ui::revision::UiSceneRevision {
    let text_shadow = TextShadow {
        color: Color(0x0000_00FF),
        radius: 2.0,
        offset_x: 1.0,
        offset_y: 1.0,
        spread: 0.0,
        blend: None,
    };
    framed_bar(
        title,
        Style {
            fill: Some(Fill::Solid(RED)),
            shadows: Some(vec![dark_shadow()]),
            ..Style::default()
        },
        vec![title_node(Style {
            text_shadows: Some(vec![text_shadow]),
            ..Style::default()
        })],
    )
}

/// A frame of red with the window's app icon in its bar, and no title.
fn iconed() -> crate::app::ui::revision::UiSceneRevision {
    framed_bar(
        "",
        Style {
            fill: Some(Fill::Solid(RED)),
            ..Style::default()
        },
        vec![app_icon_node()],
    )
}

/// A toplevel of `fixture`'s client `client` that decorates itself; its id.
fn csd(fixture: &mut Fixture, client: &mut TestClient) -> (ClientToplevel, WindowId) {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Client))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: SIZE.0,
                height: SIZE.1,
            },
        )
        .expect("mapped");
    fixture.roundtrip(client).expect("a roundtrip");
    let id = (fixture.state().windows().iter().map(|(id, _)| id))
        .last()
        .expect("a window");
    (toplevel, id)
}

/// What an icon worker of a test lives with: its wake's source and its icon roots.
type IconRig = (calloop::ping::PingSource, tempfile::TempDir);

/// An icon worker that finds nothing on disk (its icon roots are an empty directory): it
/// answers a protocol icon from its buffers, and an app id alone that there is none.
fn icon_worker() -> (IconWorker, calloop::ping::Ping, IconRig) {
    let roots = tempfile::tempdir().expect("a directory");
    let (ping, source) = calloop::ping::make_ping().expect("a ping");
    let worker =
        IconWorker::spawn_for_test(roots.path().to_path_buf(), ping.clone()).expect("a worker");
    (worker, ping, (source, roots))
}

/// The base size of a window's icon.
fn base() -> IconSize {
    IconSize::new(24.0, Scale120::ONE)
}

/// A protocol icon of black squares of 16, 24 and 32 px.
fn protocol_icon() -> Arc<ProtocolIcon> {
    let buffers = [16, 24, 32]
        .map(|edge| ProtocolIconBuffer {
            scale: 1,
            bitmap: Arc::new(IconBitmap::new(
                edge,
                edge,
                [0, 0, 0, 255].repeat((edge * edge) as usize),
            )),
        })
        .into();
    Arc::new(ProtocolIcon::new(None, buffers))
}

/// Judgment-log 149.5 (the plan's D5; what the user was told, T2): a shot's pieces keep the
/// shapes' shadows (the theme's shadow around the frame) where a share's cut them, and the
/// title's shadow in both.
#[test]
fn a_shots_pieces_keep_shapes_and_texts_shadows_where_the_shares_cut_them() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    draw.publish(window, &shadowed("kokeWM"));
    let spot = spot(&fixture, window);
    let title = title_part(&mut draw, window, Part::Content);
    let title_shadow = title_part(&mut draw, window, Part::TextShadow(0));
    let texts = |made: &CardPieces<RecordingTexture>| {
        has_plane(made.pieces(), &title) && has_plane(made.pieces(), &title_shadow)
    };

    let shared = settled(
        &mut draw,
        |d| d.share(&fixture, window, &spot).expect("dressed"),
        texts,
    );
    let shot = settled(
        &mut draw,
        |d| {
            (d.shot(&fixture, window, &spot, viewer(1, true))
                .expect("dressed"))
            .pieces
        },
        texts,
    );
    let shared = kinds(shared.pieces());
    let shot = kinds(shot.pieces());
    assert!(
        !shared.contains(&"shadow"),
        "the share cuts them: {shared:?}"
    );
    assert!(shot.contains(&"shadow"), "the shot keeps them: {shot:?}");
}

/// Judgment-log 149.5 (T10, `--no-shadow`): a shot that asks for no shadow cuts its shapes'
/// shadows as a share does, and keeps its title's shadow.
#[test]
fn a_shot_without_shadow_cuts_its_shapes_shadows_and_keeps_its_texts_shadows() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    draw.publish(window, &shadowed("kokeWM"));
    let spot = spot(&fixture, window);
    let title_shadow = title_part(&mut draw, window, Part::TextShadow(0));
    let shot = settled(
        &mut draw,
        |d| {
            (d.shot(&fixture, window, &spot, viewer(1, false))
                .expect("dressed"))
            .pieces
        },
        |made| has_plane(made.pieces(), &title_shadow),
    );
    let kinds = kinds(shot.pieces());
    assert!(!kinds.contains(&"shadow"), "no shape's shadow: {kinds:?}");
    assert!(kinds.contains(&"shape"), "its frame: {kinds:?}");
}

/// Judgment-log 149.5 (D5 in the words of the skeptic's C13; T5): a shot's glass is its tint
/// (no glass: nothing lies behind the window in the picture), and a shader fill draws nothing
/// in it (its cache may hold a backdrop's pixels), where the screen draws it; a gradient fill
/// is drawn.
#[test]
fn a_shots_glass_is_its_tint_and_its_shader_fill_draws_nothing() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    draw.publish(window, &framed_in(RED, Some(glass_bar())));
    let spot = spot(&fixture, window);
    let shot = draw
        .shot(&fixture, window, &spot, viewer(1, true))
        .expect("dressed");
    let glassy = kinds(shot.pieces.pieces());
    assert!(glassy.contains(&"tint"), "its glass's tint: {glassy:?}");
    assert!(!glassy.contains(&"glass"), "no glass: {glassy:?}");

    let gradient = Style {
        fill: Some(Fill::Gradient(Gradient {
            shape: None,
            stops: vec![
                Stop {
                    offset: 0.0,
                    color: Color(0x2050_C0FF),
                },
                Stop {
                    offset: 1.0,
                    color: Color(0x80A0_FFFF),
                },
            ],
        })),
        ..Style::default()
    };
    draw.publish(
        window,
        &framed_looking((SIZE.0 as u32, SIZE.1 as u32), gradient, Some(shader_bar())),
    );
    // The first frame asks for the fill's texture, the second draws it.
    draw.output_frame(&mut fixture, false);
    draw.output_frame(&mut fixture, false);
    let id = fixture.output_ids()[0];
    let fills = |pieces: &[UiPiece<RecordingTexture>]| {
        kinds(pieces).iter().filter(|k| **k == "fill").count()
    };
    let latest = draw.paint.latest_pieces(window, id).expect("drawn");
    assert_eq!(
        fills(latest.pieces()),
        2,
        "the screen's gradient and shader"
    );
    let shot = draw
        .shot(&fixture, window, &spot, viewer(2, true))
        .expect("dressed");
    assert_eq!(fills(shot.pieces.pieces()), 1, "the gradient alone");
}

/// Judgment-log 149.5 (the user's 「テーマに従う」, J-12341; T6): a shot is made of the revision
/// the window shows now: a maximized window's (whose theme casts no shadow: a transparent one)
/// has no shadow, the restored one's has.
#[test]
fn a_shot_is_made_of_the_revision_the_window_shows_now() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    let spot = spot(&fixture, window);
    draw.publish(window, &framed_in(RED, None));
    let restored = draw
        .shot(&fixture, window, &spot, viewer(1, true))
        .expect("dressed");
    let restored = kinds(restored.pieces.pieces());
    assert!(restored.contains(&"shadow"), "{restored:?}");

    let none = Shadow {
        color: Color(0x0000_0000),
        ..dark_shadow()
    };
    draw.publish(
        window,
        &framed_casting((SIZE.0 as u32, SIZE.1 as u32), RED, None, vec![none]),
    );
    let maximized = draw
        .shot(&fixture, window, &spot, viewer(2, true))
        .expect("dressed");
    let maximized = kinds(maximized.pieces.pieces());
    assert!(!maximized.contains(&"shadow"), "{maximized:?}");
    assert!(maximized.contains(&"shape"), "its frame: {maximized:?}");
}

/// Judgment-log 149.5 (the plan's D14; T11): a minimized window's shot is dressed where the
/// window rests (its geometry's corner at its place, the tree's origin snapped there on its
/// output), its shadow kept, its glass's tint drawn and no glass: the twin of a hidden
/// window's share.
#[test]
fn a_minimized_windows_shot_is_dressed_where_it_rests() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (minimize, window) = ssd(&mut fixture, &mut client, SIZE);
    client.set_minimized(minimize).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(fixture.state().windows.shown_at(window).is_none(), "hidden");
    let mut draw = Draw::new();
    draw.publish(window, &framed_in(RED, Some(glass_bar())));
    let spot = spot(&fixture, window);
    let shot = draw
        .shot(&fixture, window, &spot, viewer(1, true))
        .expect("dressed");

    let state = fixture.state();
    let out = state
        .output_frame(fixture.output_ids()[0])
        .expect("the output");
    let record = state.windows().get(window).expect("the window");
    let frame = state.windows.position(window).expect("placed");
    let rests = state.geometry_corner(record.window(), frame);
    assert_eq!(
        shot.pieces.tree(),
        tree_origin_at(record.window(), rests, &out).expect("a place"),
        "where it rests"
    );
    let kinds = kinds(shot.pieces.pieces());
    assert!(kinds.contains(&"shadow"), "its shadow: {kinds:?}");
    assert!(kinds.contains(&"tint"), "its glass's tint: {kinds:?}");
    assert!(kinds.contains(&"shape"), "its frame: {kinds:?}");
    assert!(!kinds.contains(&"glass"), "no glass: {kinds:?}");
}

/// Judgment-log 149.5 (the plan's D15; T6): a window that decorates itself and a fullscreen
/// one are not dressed for a shot; a window kokeWM decorates is. The fullscreen window is
/// refused by what kokeWM decorates now, also while the draw path still holds a revision of
/// it (published here: the fixture's draw path holds none once it is fullscreen, as after the
/// loop that learns it).
#[test]
fn a_csd_or_fullscreen_window_is_not_dressed_for_a_shot() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, decorated) = ssd(&mut fixture, &mut client, SIZE);
    let (_, client_side) = csd(&mut fixture, &mut client);
    let (full, fullscreen) = ssd(&mut fixture, &mut client, SIZE);
    client.set_fullscreen(full).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_configure_and_attach(full).expect("acked");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let held = framed_in(RED, None);
    (fixture.state_mut().ui_paint).published(fullscreen, Some(UiShows::Decoration(held)));
    let state = fixture.state();
    assert!(state.shot_dress(decorated, Scale120::ONE).is_ok());
    assert_eq!(
        state.shot_dress(client_side, Scale120::ONE).err(),
        Some(Undressed::NoDecoration),
        "its own decoration"
    );
    assert!(
        state.ui_paint.insets(fullscreen).is_some(),
        "the draw path still holds its revision"
    );
    assert_eq!(
        state.shot_dress(fullscreen, Scale120::ONE).err(),
        Some(Undressed::NoDecoration),
        "fullscreen"
    );
}

/// Judgment-log 149.5 (a decoration's rule for shares and cards, J-10764): pieces that draw
/// nothing in an image leave the shot undressed.
#[test]
fn a_shot_whose_decoration_draws_nothing_is_undressed() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    draw.publish(
        window,
        &framed_looking((SIZE.0 as u32, SIZE.1 as u32), Style::default(), None),
    );
    let spot = spot(&fixture, window);
    assert_eq!(
        draw.shot(&fixture, window, &spot, viewer(1, true)).err(),
        Some(Undressed::NothingDrawn)
    );
}

/// Judgment-log 149.5 (the skeptic's F7, the plan's D7): each shot's texts have holders of
/// their own, beside the screen's, so that a text it has not drawn is one not up; they go when
/// the shot ends (told, or once a loop no longer names it), the screen's staying.
#[test]
fn each_shot_has_text_holders_of_its_own_and_they_go_when_it_ends() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    draw.publish(
        window,
        &decoration_for("kokeWM", None, (SIZE.0 as u32, SIZE.1 as u32)),
    );
    draw.output_frame(&mut fixture, false);
    let screen = draw.paint.texts().usage().holders;
    assert!(screen > 0, "the title's holder");
    let spot = spot(&fixture, window);
    let (first, second) = (viewer(1, true), viewer(2, false));
    draw.shot(&fixture, window, &spot, first).expect("dressed");
    draw.shot(&fixture, window, &spot, second).expect("dressed");
    let holders = |draw: &Draw| draw.paint.texts().usage().holders;
    assert_eq!(holders(&draw), 3 * screen, "each shot's own");

    draw.paint.forget_shot_texts(first);
    assert_eq!(holders(&draw), 2 * screen, "the first's go");
    draw.paint.follow_frame_shares(&[], &[second]);
    assert_eq!(holders(&draw), 2 * screen, "kept while it is under way");
    draw.paint.follow_frame_shares(&[], &[]);
    assert_eq!(holders(&draw), screen, "the screen's stay");
}

/// Judgment-log 149.5 (F7, D7): a shot's fresh holder of the title asks for its raster, and the
/// shot is unready (by the title) until the raster is up; then it draws it.
#[test]
fn a_shot_is_unready_until_its_title_is_up() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    draw.publish(
        window,
        &decoration_for("kokeWM", None, (SIZE.0 as u32, SIZE.1 as u32)),
    );
    let spot = spot(&fixture, window);
    let first = draw
        .shot(&fixture, window, &spot, viewer(1, true))
        .expect("dressed");
    assert_eq!(first.unready, 1, "the title");
    assert!(draw.paint.texts().has_requests(), "asked for");

    let title = title_part(&mut draw, window, Part::Content);
    let ready = settled(
        &mut draw,
        |d| {
            d.shot(&fixture, window, &spot, viewer(1, true))
                .expect("dressed")
        },
        |made: &ShotPieces<RecordingTexture>| made.unready == 0,
    );
    assert!(has_plane(ready.pieces.pieces(), &title), "the title drawn");
}

/// Judgment-log 149.5 (D7): a text's shadow and a declared image not up count as a title does.
#[test]
fn a_shots_text_shadows_and_images_count_until_they_are_up() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    let spot = spot(&fixture, window);
    draw.publish(window, &shadowed("kokeWM"));
    let first = draw
        .shot(&fixture, window, &spot, viewer(1, true))
        .expect("dressed");
    assert_eq!(first.unready, 2, "the title and its shadow");
    settled(
        &mut draw,
        |d| {
            d.shot(&fixture, window, &spot, viewer(1, true))
                .expect("dressed")
        },
        |made: &ShotPieces<RecordingTexture>| made.unready == 0,
    );

    let rgba = vec![5; 4 * 4 * 4];
    let image = DeclareImage {
        key: ImageKey::of(4, 4, 120, &rgba).as_bytes().to_vec(),
        width: 4,
        height: 4,
        scale120: 120,
        rgba,
    };
    draw.images.declare(image.clone()).expect("declared");
    let untitled = decoration_with("", Some(&image.key), (SIZE.0 as u32, SIZE.1 as u32), RED);
    draw.publish(window, &untitled);
    let first = draw
        .shot(&fixture, window, &spot, viewer(2, true))
        .expect("dressed");
    assert_eq!(first.unready, 1, "the image");
    draw.run();
    let up = draw
        .shot(&fixture, window, &spot, viewer(2, true))
        .expect("dressed");
    assert_eq!(up.unready, 0, "the image went up");
}

/// Judgment-log 149.5 (F7: one GPU raster per key serves every holder): a shot of a title the
/// screen shows already, at the same scale and place, is ready on its first make.
#[test]
fn a_shot_of_a_title_the_screen_shows_is_ready_at_once() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    draw.publish(
        window,
        &decoration_for("kokeWM", None, (SIZE.0 as u32, SIZE.1 as u32)),
    );
    let title = title_part(&mut draw, window, Part::Content);
    let id = fixture.output_ids()[0];
    for round in 0.. {
        draw.output_frame(&mut fixture, false);
        let latest = draw.paint.latest_pieces(window, id).expect("drawn");
        if has_plane(latest.pieces(), &title) {
            break;
        }
        assert!(round < 10_000, "the screen did not draw the title");
        draw.run();
        std::thread::sleep(Duration::from_millis(1));
    }
    let spot = spot(&fixture, window);
    let shot = draw
        .shot(&fixture, window, &spot, viewer(1, true))
        .expect("dressed");
    assert_eq!(shot.unready, 0);
    assert!(has_plane(shot.pieces.pieces(), &title), "the title drawn");
}

/// Judgment-log 149.5 (D7, the review's C-m13): a window that has no icon never makes a shot
/// wait: one without a source, one whose lookup answered that there is none, and one whose
/// lookup no worker can answer (the screen never draws an icon for any of them).
#[test]
fn a_window_without_an_icon_never_waits_for_one() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, sourceless) = ssd(&mut fixture, &mut client, SIZE);
    let (_, missing) = ssd(&mut fixture, &mut client, SIZE);

    let mut workerless = Draw::new();
    workerless.publish(sourceless, &iconed());
    workerless
        .paint
        .icons
        .set_sources(sourceless, "kokewm-test-app", None, base());
    let spot_of = spot(&fixture, sourceless);
    let made = workerless
        .shot(&fixture, sourceless, &spot_of, viewer(1, true))
        .expect("dressed");
    assert_eq!(made.unready, 0, "no worker answers its lookup");

    let mut draw = Draw::new();
    let (worker, ping, _rig) = icon_worker();
    draw.paint.icons.set_worker(worker, ping);
    draw.publish(sourceless, &iconed());
    draw.paint.icons.set_sources(sourceless, "", None, base());
    let made = draw
        .shot(&fixture, sourceless, &spot_of, viewer(2, true))
        .expect("dressed");
    assert_eq!(made.unready, 0, "no source");

    draw.publish(missing, &iconed());
    draw.paint
        .icons
        .set_sources(missing, "kokewm-test-no-such-app", None, base());
    for round in 0.. {
        if draw.paint.icons.poll().0 {
            break;
        }
        assert!(round < 10_000, "the worker did not answer");
        std::thread::sleep(Duration::from_millis(1));
    }
    let spot_of = spot(&fixture, missing);
    let made = draw
        .shot(&fixture, missing, &spot_of, viewer(3, true))
        .expect("dressed");
    assert_eq!(made.unready, 0, "its lookup answered that there is none");
}

/// Judgment-log 149.5 (D7, the review's C-m13, R18): a window whose icon lookup has not
/// answered makes a shot wait (the screen draws the icon once it answers); once it answered
/// and the icon is up, the shot is ready and draws it.
#[test]
fn a_window_whose_icon_lookup_has_not_answered_waits_for_it() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    let (worker, ping, _rig) = icon_worker();
    draw.paint.icons.set_worker(worker, ping);
    draw.publish(window, &iconed());
    draw.paint
        .icons
        .set_sources(window, "", Some(protocol_icon()), base());
    let spot = spot(&fixture, window);
    let first = draw
        .shot(&fixture, window, &spot, viewer(1, true))
        .expect("dressed");
    assert_eq!(first.unready, 1, "its icon's lookup is under way");

    let ready = settled(
        &mut draw,
        |d| {
            d.paint.icons.poll();
            d.shot(&fixture, window, &spot, viewer(1, true))
                .expect("dressed")
        },
        |made: &ShotPieces<RecordingTexture>| made.unready == 0,
    );
    let planes = (ready.pieces.pieces().iter())
        .filter(|p| matches!(p, UiPiece::Plane { .. }))
        .count();
    assert_eq!(planes, 1, "its icon drawn");
}

/// Judgment-log 149.5 (a share's rule, judgment-log 144.7: Codex's review of the fixup,
/// P2-1): what a shot's texts ask (its pieces are made after the loop's exchange) goes to the
/// text worker at once.
#[test]
fn a_shots_texts_ask_like_a_shares() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    draw.publish(
        window,
        &decoration_for("kokeWM", None, (SIZE.0 as u32, SIZE.1 as u32)),
    );
    let spot = spot(&fixture, window);
    draw.shot(&fixture, window, &spot, viewer(1, true))
        .expect("dressed");
    assert!(
        draw.paint.texts().has_requests(),
        "the shot's title asks for its raster"
    );
    draw.paint.send_text_requests();
    assert!(!draw.paint.texts().has_requests(), "sent");
}

/// SHOT-A#2 (chapter 151): a decoration that is only a title (no fill, no shadow) draws
/// nothing in an image while its title is not up; the shot is not undressed at once then: it
/// tells how many lookups are not up (the shot waits for them, `ShotLook::made`), and once
/// the title is up it is dressed with it.
#[test]
fn an_undressed_shot_of_a_cold_title_waits() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    draw.publish(
        window,
        &framed_bar(
            "kokeWM",
            Style::default(),
            vec![title_node(Style::default())],
        ),
    );
    let spot = spot(&fixture, window);
    let cold = draw.shot(&fixture, window, &spot, viewer(1, true));
    let Ok(cold) = cold else {
        panic!("a cold title: the shot waits for it, not undressed at once: {cold:?}");
    };
    assert!(cold.unready >= 1, "the title not up: {}", cold.unready);
    assert!(
        !cold.pieces.draw_in_an_image(),
        "the premise: nothing else of the decoration draws"
    );

    let title = title_part(&mut draw, window, Part::Content);
    let ready = settled(
        &mut draw,
        |d| d.shot(&fixture, window, &spot, viewer(1, true)),
        |made| made.as_ref().is_ok_and(|made| made.unready == 0),
    )
    .expect("dressed");
    assert!(
        ready.pieces.draw_in_an_image() && has_plane(ready.pieces.pieces(), &title),
        "the title drawn"
    );
}

/// SHOT-A#3 (chapter 151): a shot's holder that drew a title draws no earlier raster when the
/// title changes while the shot waits: the new title counts as not up (and nothing of the
/// title is drawn) until its raster is up, then it is drawn.
#[test]
fn a_stale_title_raster_counts_as_unready() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    let size = (SIZE.0 as u32, SIZE.1 as u32);
    draw.publish(window, &decoration_for("kokeWM", None, size));
    let spot = spot(&fixture, window);
    let title = title_part(&mut draw, window, Part::Content);
    let first = settled(
        &mut draw,
        |d| {
            d.shot(&fixture, window, &spot, viewer(1, true))
                .expect("dressed")
        },
        |made: &ShotPieces<RecordingTexture>| made.unready == 0,
    );
    assert!(
        has_plane(first.pieces.pieces(), &title),
        "the premise: the first title drawn"
    );

    draw.publish(window, &decoration_for("another title", None, size));
    let changed = draw
        .shot(&fixture, window, &spot, viewer(1, true))
        .expect("dressed");
    assert!(
        changed.unready >= 1 && !has_plane(changed.pieces.pieces(), &title),
        "the new title not up: counted, and the earlier one not drawn ({} unready)",
        changed.unready
    );

    let ready = settled(
        &mut draw,
        |d| {
            d.shot(&fixture, window, &spot, viewer(1, true))
                .expect("dressed")
        },
        |made: &ShotPieces<RecordingTexture>| made.unready == 0,
    );
    assert!(
        has_plane(ready.pieces.pieces(), &title),
        "the new title drawn"
    );
}

/// HM-3 of chapter 151's CP3 review (SHOT-A#3, its option (a) kept): when a shot's title changes
/// after its first title was up and the new one does not come up while the shot waits (here the
/// draw path never runs again: a want changing on and on, or a slow worker), every make leaves
/// the title out, draws the rest of the frame and counts the title as not up. Past its readiness
/// bound (0.5 s) the shot is drawn so, dressed without a title, and says it was not ready
/// (`app::screenshot::window_tests::a_shot_past_its_readiness_bound_is_written_and_says_it_was_not_ready`).
#[test]
fn a_title_never_up_after_a_change_is_left_out_at_the_bound() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    let size = (SIZE.0 as u32, SIZE.1 as u32);
    draw.publish(window, &decoration_for("kokeWM", None, size));
    let spot = spot(&fixture, window);
    let title = title_part(&mut draw, window, Part::Content);
    let first = settled(
        &mut draw,
        |d| {
            d.shot(&fixture, window, &spot, viewer(1, true))
                .expect("dressed")
        },
        |made: &ShotPieces<RecordingTexture>| made.unready == 0,
    );
    assert!(
        has_plane(first.pieces.pieces(), &title),
        "the premise: the first title drawn"
    );

    for changed in ["another title", "a third title", "a fourth title"] {
        draw.publish(window, &decoration_for(changed, None, size));
        for _ in 0..3 {
            let made = draw
                .shot(&fixture, window, &spot, viewer(1, true))
                .expect("dressed");
            assert!(
                made.pieces.draw_in_an_image()
                    && made.unready >= 1
                    && !has_plane(made.pieces.pieces(), &title),
                "{changed:?}: the frame drawn, the title left out and counted ({} unready)",
                made.unready
            );
        }
    }
}
