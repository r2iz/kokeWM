// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 of the policy's cursors (m6-plan 4.8, C2) against the headless fixture: which declared
//! cursor shows where the pointer is (a node of a decoration the policy declared, a window,
//! anywhere), on which outputs it shows, when none does, and what the plane policy decides of
//! each output's frame from the scene: only the outputs a replacing cursor shows on stop
//! using the cursor plane, and a decorating cursor leaves the plain cursor on it but keeps
//! the primary plane composited. (A fullscreen client's dmabuf kept off the primary plane on
//! the fake chain is `app::output_planes`'s test.)

use std::rc::Rc;

use koke_color::OutputColor;
use koke_geom::{Point, Size, Transform};
use koke_policy::contract::ui::UiSlotKind;
use koke_policy::contract::ui::{UiDecoration, UiNodeId};
use koke_policy::contract::{
    Answer, Command, DeclareImage, DecorationMode as PolicyDecoration, FromPolicy, ManageReply,
    Point as PolicyPoint, PolicyWindowId, Rect as PolicyRect, Reply, RequestKind, ToPolicy,
    UiDeclare, UiSlotId, WindowMatch, WindowState,
};

use super::declared::{
    CursorDeclaration, CursorForm, CursorId, CursorRefused, CursorScope, UiNodeRef,
};
use super::facts::scene_cursor_facts;
use super::look::Look;
use super::plane_tests::output_frame;
use crate::app::color::scanout_eligibility;
use crate::app::policy::bridge::policy_window;
use crate::app::policy::images::{ImageKey, UnknownImage};
use crate::app::policy::remote::ConnectionId;
use crate::app::ui::test_support::{bar, bar_for};
use crate::elements::joined::{JoinedCursor, JoinedLayout};
use crate::elements::scene::{SceneCursorDecoration, SceneSnapshot};
use crate::input::OutputId;
use crate::output::planes::{
    Capture, CursorMisfit, CursorPath, CursorReason, CursorWish, Depth, EncodeFacts, OutputFacts,
    PlaneSettings, PlaneWish, ScanoutReason, decide,
};
use crate::testkit::client::{DecorationMode, ShmContents, TestClient};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fake_policy::FakePolicy;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;

/// The largest cursor the outputs' planes take in these tests.
const PLANE: i32 = 256;

/// `width` by `height` pixels of `seed`, for scale 1.
fn image(seed: u8, width: u32, height: u32) -> DeclareImage {
    image_at(seed, (width, height), 120)
}

/// `width` by `height` pixels of `seed`, for the scale `scale120`.
fn image_at(seed: u8, (width, height): (u32, u32), scale120: u32) -> DeclareImage {
    let rgba = vec![seed; (width * height * 4) as usize];
    DeclareImage {
        key: (ImageKey::of(width, height, scale120, &rgba).as_bytes()).to_vec(),
        width,
        height,
        scale120,
        rgba,
    }
}

/// The seed of the image a cursor of the policy's shows (its pixels are all of it).
fn seed_of(shown: &SceneCursorDecoration) -> u8 {
    shown.picture.pixels[0]
}

fn key_of(image: &DeclareImage) -> ImageKey {
    ImageKey::from_wire(&image.key).expect("a key")
}

fn cursor(
    id: u32,
    scope: CursorScope,
    form: CursorForm,
    image: &DeclareImage,
) -> CursorDeclaration {
    CursorDeclaration {
        id: CursorId(id),
        look: Look::Image(key_of(image)),
        hotspot: PolicyPoint { x: 0.0, y: 0.0 },
        scope,
        form,
        brightness: 1.0,
        live: None,
    }
}

fn any_window() -> CursorScope {
    CursorScope::Windows(WindowMatch {
        app_id: String::new(),
        roles: Vec::new(),
    })
}

/// The store holds `image`, and the policy declares `cursor`.
fn declare(fixture: &mut Fixture, image: DeclareImage, cursor: CursorDeclaration) {
    fixture.state_mut().restore_policy_images([image]);
    fixture
        .state_mut()
        .declare_policy_cursor(cursor)
        .expect("declared");
}

fn with_theme(mut fixture: Fixture) -> Fixture {
    fixture
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
    fixture
}

/// A 64x48 window at the origin of the first output.
fn window(fixture: &mut Fixture) -> TestClient {
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    client
}

/// Where `shown` is on the desktop: its corner and its size.
fn place(shown: &SceneCursorDecoration) -> ((f64, f64), (f64, f64)) {
    let (at, size) = (shown.picture.loc, shown.size);
    ((at.x(), at.y()), (size.w(), size.h()))
}

/// Output `id`'s scene now, and the plane policy's wish for its frame on an SDR 8-bit output
/// whose chain has a cursor plane: the cursor's facts and the frame's as the TTY gathers
/// them (`app::output_planes`).
fn wish(fixture: &mut Fixture, id: OutputId) -> (PlaneWish, SceneSnapshot) {
    let frame = fixture.state().output_frame(id).expect("the output");
    let scene = fixture.state_mut().scene_for(id);
    let cursor = scene_cursor_facts(&scene, frame.scale());
    let mut facts = scene.scanout_facts(&frame, cursor, &|_| false, &scanout_eligibility);
    if let Some(decoration) = &mut facts.frame.cursor_decoration {
        decoration.joined_size = JoinedLayout::of(&scene, &frame).map(|layout| layout.size());
    }
    let output = OutputFacts {
        encode: EncodeFacts::of(&OutputColor::Sdr.encode_plan()),
        lut: None,
        depth: Depth::Bits8,
        transform: Transform::Normal,
        capture: Capture::None,
        locked: false,
        cursor_plane: Some(Size::new(PLANE, PLANE).expect("a size")),
        cursor_plane_hdr_verified: false,
        cursor_rest: None,
        cursor_throttled: false,
        settings: PlaneSettings {
            direct: true,
            overlay: true,
            rgb10: false,
            hdr10: false,
            cursor_plane: true,
            hdr_cursor_plane: false,
        },
        indicator: scene.indicator.is_some(),
    };
    (decide(&output, &facts.frame), scene)
}

/// The wish for the cursor on output `id`, and whether it is one of the policy's that
/// replaces the plain cursor.
fn path(fixture: &mut Fixture, id: OutputId) -> (CursorWish, bool) {
    let (wished, scene) = wish(fixture, id);
    let replaces = scene.cursor_decoration.is_some_and(|d| d.replaces);
    (wished.cursor, replaces)
}

const ON_PLANE: CursorWish = CursorWish {
    path: CursorPath::Plane,
    reason: CursorReason::Plane,
};
const HIDDEN: CursorWish = CursorWish {
    path: CursorPath::Hidden,
    reason: CursorReason::Hidden,
};
/// [`path`]'s: the plain cursor on its plane, one that replaces it there, and none.
const PLAIN: (CursorWish, bool) = (ON_PLANE, false);
const REPLACED: (CursorWish, bool) = (ON_PLANE, true);
const OFF: (CursorWish, bool) = (HIDDEN, false);

/// m6-plan 4.8, C2's L2: a cursor that replaces the plain one is on the cursor plane of the
/// outputs it shows on only, and hides the plain cursor from every output; where it does not
/// apply, the plain cursor is on its plane again. Its image is where its hotspot puts it on
/// the pointer, on each output it touches.
#[test]
fn a_replacing_cursor_takes_the_plane_of_the_outputs_it_shows_on_only() {
    let mut fixture = with_theme(Fixture::two_outputs().expect("a fixture"));
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let _client = window(&mut fixture);
    // Made for the left output's scale, 1.5.
    let on_windows = image_at(1, (24, 24), 180);
    declare(
        &mut fixture,
        on_windows.clone(),
        cursor(1, any_window(), CursorForm::Replace, &on_windows),
    );

    fixture.pointer_at(10.0, 20.0);
    let (wished, scene) = wish(&mut fixture, left);
    assert_eq!(wished.cursor, ON_PLANE, "on the window");
    assert!(scene.cursor.is_none(), "the plain cursor replaced");
    let shown = scene
        .cursor_decoration
        .as_ref()
        .expect("a cursor of the policy's");
    assert_eq!(place(shown), ((10.0, 20.0), (16.0, 16.0)));
    assert_eq!((shown.replaces, shown.brightness), (true, 1.0));
    assert_eq!(seed_of(shown), 1, "its image's pixels");
    let (wished, scene) = wish(&mut fixture, right);
    assert_eq!(wished.cursor, HIDDEN, "not on the right output");
    assert!(scene.cursor_decoration.is_none());

    fixture.pointer_at(1300.0, 100.0);
    assert_eq!(
        path(&mut fixture, right),
        PLAIN,
        "off the window: the plain cursor"
    );
    assert_eq!(path(&mut fixture, left), OFF);

    let everywhere = image(2, 32, 16);
    declare(
        &mut fixture,
        everywhere.clone(),
        cursor(2, CursorScope::Everywhere, CursorForm::Replace, &everywhere),
    );
    fixture.pointer_at(1270.0, 100.0);
    let stretched = CursorWish {
        path: CursorPath::Composited,
        reason: CursorReason::Misfit(CursorMisfit::Scaled),
    };
    assert_eq!(
        path(&mut fixture, left),
        (stretched, true),
        "1270 to 1302 on both; made for the right output's scale, 1"
    );
    assert_eq!(path(&mut fixture, right), REPLACED, "1270 to 1302 on both");
    fixture.pointer_at(1300.0, 100.0);
    assert_eq!(path(&mut fixture, right), REPLACED);
    assert_eq!(path(&mut fixture, left), OFF, "from 1300");

    fixture.state_mut().forget_policy_cursor(CursorId(2));
    assert_eq!(path(&mut fixture, right), PLAIN, "cursor 2 forgotten");
    fixture.pointer_at(10.0, 20.0);
    assert_eq!(
        path(&mut fixture, left),
        REPLACED,
        "cursor 1 still on the window"
    );
    fixture.state_mut().forget_policy_cursors();
    assert_eq!(path(&mut fixture, left), PLAIN, "the plain cursor again");
}

/// A cursor that decorates the plain one (12 の 27: under it) leaves the plain cursor on its
/// plane: with it, as one picture that leaves the primary plane as it was, while the plane
/// holds the two; or else drawn in its tile, which keeps the primary plane of the outputs it
/// shows on composited. The outputs it is not on are as they were.
#[test]
fn a_decorating_cursor_is_on_the_plane_with_the_plain_cursor_or_composited_under_it() {
    let mut fixture = with_theme(Fixture::two_outputs().expect("a fixture"));
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let _client = window(&mut fixture);
    // Both are made for the left output's scale, 1.5.
    let decoration = image_at(3, (24, 24), 180);
    let mut decorating = cursor(
        1,
        CursorScope::Everywhere,
        CursorForm::Decorate,
        &decoration,
    );
    decorating.hotspot = PolicyPoint { x: 8.0, y: 8.0 };
    declare(&mut fixture, decoration, decorating);

    fixture.pointer_at(100.0, 100.0);
    let (wished, scene) = wish(&mut fixture, left);
    assert_eq!(wished.cursor, ON_PLANE);
    assert!(scene.cursor.is_some(), "the plain cursor stays");
    let decoration = scene.cursor_decoration.as_ref().expect("the decoration");
    assert!(!decoration.replaces);
    assert_eq!(place(decoration), ((92.0, 92.0), (16.0, 16.0)));
    assert!(wished.joined, "one picture");
    assert_eq!(wished.scanout.primary, ScanoutReason::NoCandidate);

    fixture.state_mut().forget_policy_cursors();
    // As wide as the plane from the pointer on, and the arrow's image begins left of that.
    let large = image_at(4, (PLANE.unsigned_abs(), 24), 180);
    let decorating = cursor(2, CursorScope::Everywhere, CursorForm::Decorate, &large);
    declare(&mut fixture, large, decorating);
    let (wished, _) = wish(&mut fixture, left);
    assert_eq!(wished.cursor, ON_PLANE, "the plain cursor alone");
    assert!(!wished.joined, "the two are larger than the plane");
    assert_eq!(wished.scanout.primary, ScanoutReason::CursorDecoration);
    assert!(!wished.flags.primary);
    let (wished, _) = wish(&mut fixture, right);
    assert!(!wished.joined);
    assert_eq!(
        wished.scanout.primary,
        ScanoutReason::NoCandidate,
        "not on the right output"
    );
}

/// Wherever the pointer goes, a decoration is as far from the plain cursor's image on the
/// pixel grid: the picture that joins the two is made once, and moves.
#[test]
fn a_decoration_moves_with_the_plain_cursor_as_one_picture() {
    for scale in [120, 150, 180, 210] {
        let mut fixture = with_theme(Fixture::new().expect("a fixture"));
        fixture.change_output(output_frame(scale));
        let decoration = image_at(5, (67, 67), scale);
        let mut decorating = cursor(
            1,
            CursorScope::Everywhere,
            CursorForm::Decorate,
            &decoration,
        );
        let middle = 67.0 * 60.0 / f64::from(scale);
        decorating.hotspot = PolicyPoint {
            x: middle,
            y: middle,
        };
        declare(&mut fixture, decoration, decorating);
        let id = fixture.output_id();
        let frame = fixture.state().output_frame(id).expect("the output");
        let mut joined = JoinedCursor::default();
        let mut first: Option<Rc<[u8]>> = None;
        for step in 0..200 {
            let step = f64::from(step);
            fixture.pointer_at(60.0 + step * 0.37, 70.0 + step);
            let scene = fixture.state_mut().scene_for(id);
            let layout = JoinedLayout::of(&scene, &frame).expect("two pictures");
            let pixels = joined.join(&scene, &layout).expect("joined").pixels;
            let first = first.get_or_insert_with(|| Rc::clone(&pixels));
            assert!(Rc::ptr_eq(first, &pixels), "scale {scale}, step {step}");
        }
    }
}

/// A 64x48 window at the origin that kokeWM decorates (no policy: 3 px of border all round
/// and a 25 px title bar, its frame 70x79).
fn decorated_window(fixture: &mut Fixture) -> TestClient {
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("mapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
}

/// None of the policy's cursors shows while the client hid the cursor, nor while the session
/// is locked; one that replaces the plain cursor does not while kokeWM shows its own shape
/// (its grabs', its decorations' edges' resize arrows: J-4597), one that decorates it still
/// does. kokeWM's arrow on a title bar is no shape of its own (CP-M6-4 H3-1).
#[test]
fn no_cursor_of_the_policys_shows_hidden_locked_or_under_kokewms_own_shape() {
    let mut fixture = with_theme(Fixture::new().expect("a fixture"));
    let id = fixture.output_id();
    let mut client = decorated_window(&mut fixture);
    let replacing = image(4, 16, 16);
    let decorating = image(5, 16, 16);
    declare(
        &mut fixture,
        replacing.clone(),
        cursor(1, any_window(), CursorForm::Replace, &replacing),
    );
    declare(
        &mut fixture,
        decorating.clone(),
        cursor(
            2,
            CursorScope::Everywhere,
            CursorForm::Decorate,
            &decorating,
        ),
    );
    let shown = |fixture: &mut Fixture, at: (f64, f64)| {
        fixture.pointer_at(at.0, at.1);
        fixture
            .state_mut()
            .scene_cursor_decoration(id)
            .map(|d| d.replaces)
    };
    assert_eq!(
        shown(&mut fixture, (10.0, 40.0)),
        Some(true),
        "on the window"
    );
    assert_eq!(
        shown(&mut fixture, (8.0, 10.0)),
        Some(true),
        "on its title bar: kokeWM's arrow is no shape of its own"
    );
    assert_eq!(
        shown(&mut fixture, (36.0, 1.0)),
        None,
        "on its edge: kokeWM's resize arrow"
    );
    assert!(
        fixture.state_mut().scene_cursor(id).is_some(),
        "kokeWM's shape shows"
    );
    assert_eq!(
        shown(&mut fixture, (300.0, 300.0)),
        Some(false),
        "off the window"
    );

    fixture.pointer_at(69.0, 78.0);
    fixture.button(BTN_LEFT, true);
    assert_eq!(
        shown(&mut fixture, (40.0, 40.0)),
        None,
        "a resize's grab, on the window"
    );
    assert_eq!(
        shown(&mut fixture, (300.0, 300.0)),
        Some(false),
        "a decoration under the grab's shape"
    );
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.pointer_at(10.0, 40.0);
    fixture.roundtrip(&mut client).expect("the enter");
    client.hide_cursor().expect("hidden");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture
            .state_mut()
            .scene_cursor_decoration(id)
            .map(|d| d.replaces),
        None,
        "hidden by the client"
    );

    let mut locker = fixture.connect().expect("a locker");
    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    fixture.pointer_at(300.0, 300.0);
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert_eq!(
        fixture
            .state_mut()
            .scene_cursor_decoration(id)
            .map(|d| d.replaces),
        None,
        "locked"
    );
}

/// A cursor names an image the store holds: one it does not hold is refused (the contract's
/// `UNKNOWN_IMAGE`, m6-plan 3 の 52), and nothing shows.
#[test]
fn a_cursor_of_an_unknown_image_is_refused() {
    let mut fixture = with_theme(Fixture::new().expect("a fixture"));
    let id = fixture.output_id();
    let unknown = image(6, 4, 4);
    let refused = fixture.state_mut().declare_policy_cursor(cursor(
        1,
        CursorScope::Everywhere,
        CursorForm::Replace,
        &unknown,
    ));
    assert_eq!(
        refused,
        Err(CursorRefused::UnknownImage(UnknownImage(
            unknown.key.clone()
        )))
    );
    fixture.pointer_at(10.0, 20.0);
    assert!(fixture.state_mut().scene_cursor_decoration(id).is_none());
    assert!(
        fixture.state_mut().scene_cursor(id).is_some(),
        "the plain cursor"
    );
}

/// Past 64 cursor ids (policy-v2-proto-sketch 7) a new id is refused and nothing of it
/// shows; the ids declared already may be declared again.
#[test]
fn a_cursor_past_64_ids_is_refused() {
    let mut fixture = with_theme(Fixture::new().expect("a fixture"));
    let id = fixture.output_id();
    let mut client = window(&mut fixture);
    let decorating = image(10, 4, 4);
    let replacing = image(11, 4, 4);
    fixture
        .state_mut()
        .restore_policy_images([decorating.clone(), replacing.clone()]);
    for n in 0..64 {
        fixture
            .state_mut()
            .declare_policy_cursor(cursor(
                n,
                CursorScope::Everywhere,
                CursorForm::Decorate,
                &decorating,
            ))
            .expect("declared");
    }
    fixture.pointer_at(10.0, 20.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let first = |fixture: &mut Fixture| {
        fixture
            .state_mut()
            .scene_cursor_decoration(id)
            .map(|d| d.replaces)
    };
    let past = cursor(64, any_window(), CursorForm::Replace, &replacing);
    assert_eq!(
        fixture.state_mut().declare_policy_cursor(past),
        Err(CursorRefused::TooMany)
    );
    assert_eq!(
        first(&mut fixture),
        Some(false),
        "cursor 0 still shows, not the refused window's"
    );
    fixture
        .state_mut()
        .declare_policy_cursor(cursor(
            0,
            CursorScope::Everywhere,
            CursorForm::Replace,
            &replacing,
        ))
        .expect("declared again");
    assert_eq!(first(&mut fixture), Some(true), "cursor 0 declared again");
}

/// A host of the third stage that declared `decorations` (slot, decoration) for its
/// server-side-decorated windows.
fn host(decorations: Vec<(u32, UiDecoration)>) -> (Fixture, FakePolicy, ConnectionId) {
    let mut fixture = with_theme(Fixture::new().expect("a fixture"));
    let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
    let conn = fixture.state_mut().connect_policy(ours).expect("connected");
    host.hello_in(3);
    assert!(fixture.state_mut().policy_readable(conn));
    let _welcome = host.pending();
    let commands = decorations
        .into_iter()
        .map(|(slot, decoration)| {
            Command::UiDeclare(Box::new(UiDeclare {
                slot: UiSlotId(slot),
                kind: Some(UiSlotKind::Decoration(decoration)),
                revision: 1,
            }))
        })
        .collect();
    host.send(FromPolicy::Commands(commands));
    assert!(fixture.state_mut().policy_readable(conn));
    fixture.settle(&mut []).expect("settled");
    (fixture, host, conn)
}

/// A 64x48 window (of `app_id`, if any) that asks for server-side decorations, which the
/// host places at `at`, and its id to the policy.
fn hosted_window(
    fixture: &mut Fixture,
    host: &mut FakePolicy,
    conn: ConnectionId,
    app_id: Option<&str>,
    at: (f64, f64),
) -> (TestClient, PolicyWindowId) {
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    if let Some(app_id) = app_id {
        client.set_app_id(toplevel, app_id).expect("an app id");
    }
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let request = loop {
        match host.recv() {
            Some(ToPolicy::Request(request)) => break request,
            Some(_) => {}
            None => panic!("no request came"),
        }
    };
    let RequestKind::Manage { id: window, .. } = request.kind else {
        panic!("a manage request, not {:?}", request.kind);
    };
    host.send(FromPolicy::Answer(Answer {
        seq: request.seq,
        reply: Reply::Manage(ManageReply {
            x: at.0,
            y: at.1,
            size: None,
            state: WindowState::Normal,
            focus: true,
            decoration: PolicyDecoration::Server,
            open: None,
            group: None,
            tiled: koke_policy::contract::TiledEdges::NONE,
        }),
        along: Vec::new(),
    }));
    assert!(fixture.state_mut().policy_readable(conn));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: 64,
                height: 48,
            },
        )
        .expect("mapped");
    fixture.settle(&mut [&mut client]).expect("settled");
    (client, window)
}

/// A host of the third stage that declared a 30 px bar (node 2, a title role, over the
/// client area node 4) for its server-side-decorated windows, and a 64x48 window it placed at
/// the origin.
fn hosted_bar() -> (Fixture, FakePolicy, ConnectionId, TestClient) {
    let (mut fixture, mut host, conn) = host(vec![(1, bar(30))]);
    let (client, _) = hosted_window(&mut fixture, &mut host, conn, None, (0.0, 0.0));
    (fixture, host, conn, client)
}

/// The host moves `window` to `at` at its size (no pointer motion).
fn move_hosted(
    fixture: &mut Fixture,
    host: &mut FakePolicy,
    conn: ConnectionId,
    window: PolicyWindowId,
    at: (f64, f64),
) {
    let world = fixture.state().windows().world();
    let frame = world
        .windows
        .iter()
        .find(|w| policy_window(w.id) == window)
        .expect("the window")
        .rect;
    host.send(FromPolicy::Commands(vec![Command::Place {
        id: window,
        rect: PolicyRect {
            x: at.0,
            y: at.1,
            width: frame.size().w(),
            height: frame.size().h(),
        },
        transition: None,
    }]));
    assert!(fixture.state_mut().policy_readable(conn));
    let moved = fixture.state().windows().world();
    let moved = moved
        .windows
        .iter()
        .find(|w| policy_window(w.id) == window)
        .expect("the window")
        .rect;
    assert_eq!(
        (moved.origin(), moved.size()),
        (Point::new(at.0, at.1), frame.size()),
        "moved, not resized"
    );
}

/// A node's hover over a window's over everywhere (ADR-022 decision 14), with the images the
/// host declared: on the bar (node 2, its title text in it hovered first) the hover cursor,
/// on the client area the window's, off the window the one of anywhere.
#[test]
fn a_hovered_node_of_a_policy_decoration_ranks_over_its_window() {
    let (mut fixture, mut host, conn, mut client) = hosted_bar();
    let id = fixture.output_id();
    let images = [image(7, 8, 8), image(8, 8, 8), image(9, 8, 8)];
    for image in &images {
        host.send(FromPolicy::DeclareImage(image.clone()));
    }
    assert!(fixture.state_mut().policy_readable(conn));
    let hover = CursorScope::Hover(UiNodeRef {
        slot: UiSlotId(1),
        node: UiNodeId(2),
    });
    for (n, (scope, image)) in [
        (CursorScope::Everywhere, &images[0]),
        (any_window(), &images[1]),
        (hover, &images[2]),
    ]
    .into_iter()
    .enumerate()
    {
        let id = u32::try_from(n).expect("small");
        fixture
            .state_mut()
            .declare_policy_cursor(cursor(id, scope, CursorForm::Decorate, image))
            .expect("the host's image");
    }
    let shown = |fixture: &mut Fixture, at: (f64, f64), client: &mut TestClient| {
        fixture.pointer_at(at.0, at.1);
        fixture.settle(&mut [client]).expect("settled");
        fixture
            .state_mut()
            .scene_cursor_decoration(id)
            .map(|d| seed_of(&d))
    };
    let key = |n: usize| Some(images[n].rgba[0]);
    assert_eq!(
        shown(&mut fixture, (20.0, 10.0), &mut client),
        key(2),
        "on the bar"
    );
    assert_eq!(
        shown(&mut fixture, (20.0, 50.0), &mut client),
        key(1),
        "on the client area"
    );
    assert_eq!(
        shown(&mut fixture, (300.0, 300.0), &mut client),
        key(0),
        "off the window"
    );
}

/// A cursor that replaces the plain one shows on a policy decoration's title bar: kokeWM's
/// arrow there is no shape of its own (CP-M6-4 H3-1; J-4597 guards the grabs' and the
/// edges' shapes alone). A node's hover cursor on the bar, the window's on its client area,
/// and the window's on the bar once the hover cursor is forgotten.
#[test]
fn a_replacing_cursor_shows_on_a_policy_decorations_title_bar() {
    let (mut fixture, mut host, conn, mut client) = hosted_bar();
    let id = fixture.output_id();
    let images = [image(12, 8, 8), image(13, 8, 8)];
    for image in &images {
        host.send(FromPolicy::DeclareImage(image.clone()));
    }
    assert!(fixture.state_mut().policy_readable(conn));
    let hover = CursorScope::Hover(UiNodeRef {
        slot: UiSlotId(1),
        node: UiNodeId(2),
    });
    for (n, (scope, image)) in [(any_window(), &images[0]), (hover, &images[1])]
        .into_iter()
        .enumerate()
    {
        let n = u32::try_from(n).expect("small");
        fixture
            .state_mut()
            .declare_policy_cursor(cursor(n, scope, CursorForm::Replace, image))
            .expect("the host's image");
    }
    let mut shown = |fixture: &mut Fixture, at: (f64, f64)| {
        fixture.pointer_at(at.0, at.1);
        fixture.settle(&mut [&mut client]).expect("settled");
        let (wished, scene) = wish(fixture, id);
        let shown = scene.cursor_decoration.map(|d| (seed_of(&d), d.replaces));
        (shown, wished.cursor)
    };
    let key = |n: usize| Some((images[n].rgba[0], true));
    assert_eq!(
        shown(&mut fixture, (20.0, 10.0)),
        (key(1), ON_PLANE),
        "the hover cursor on the bar"
    );
    assert_eq!(
        shown(&mut fixture, (20.0, 50.0)),
        (key(0), ON_PLANE),
        "the window's on its client area"
    );
    fixture.state_mut().forget_policy_cursor(CursorId(1));
    assert_eq!(
        shown(&mut fixture, (20.0, 10.0)),
        (key(0), ON_PLANE),
        "the window's on the bar"
    );
}

/// The cursor shows from what is under the pointer now, not from the hover the pointer's
/// last motion left (CP-M6-4 H3-2): a window the policy moves from under a still pointer
/// takes its node's hover cursor with it, and another slot's window the policy moves there
/// brings its own.
#[test]
fn a_hover_cursor_follows_the_decorations_the_policy_moves_under_a_still_pointer() {
    let (mut fixture, mut host, conn) = host(vec![
        (1, bar_for(30, "org.one")),
        (2, bar_for(30, "org.two")),
    ]);
    let id = fixture.output_id();
    let (mut one, first) =
        hosted_window(&mut fixture, &mut host, conn, Some("org.one"), (0.0, 0.0));
    let (mut two, second) =
        hosted_window(&mut fixture, &mut host, conn, Some("org.two"), (200.0, 0.0));
    let images = [image(14, 8, 8), image(15, 8, 8), image(16, 8, 8)];
    for image in &images {
        host.send(FromPolicy::DeclareImage(image.clone()));
    }
    assert!(fixture.state_mut().policy_readable(conn));
    let hover = |slot: u32| {
        CursorScope::Hover(UiNodeRef {
            slot: UiSlotId(slot),
            node: UiNodeId(2),
        })
    };
    for (n, (scope, image)) in [
        (hover(1), &images[0]),
        (CursorScope::Everywhere, &images[1]),
        (hover(2), &images[2]),
    ]
    .into_iter()
    .enumerate()
    {
        let n = u32::try_from(n).expect("small");
        fixture
            .state_mut()
            .declare_policy_cursor(cursor(n, scope, CursorForm::Decorate, image))
            .expect("the host's image");
    }
    let shown = |fixture: &mut Fixture| {
        fixture
            .state_mut()
            .scene_cursor_decoration(id)
            .map(|d| seed_of(&d))
    };
    let key = |n: usize| Some(images[n].rgba[0]);
    fixture.pointer_at(20.0, 10.0);
    fixture.settle(&mut [&mut one, &mut two]).expect("settled");
    assert_eq!(shown(&mut fixture), key(0), "on the first window's bar");

    move_hosted(&mut fixture, &mut host, conn, first, (400.0, 300.0));
    fixture.settle(&mut [&mut one, &mut two]).expect("settled");
    assert_eq!(
        shown(&mut fixture),
        key(1),
        "the bar went from under the pointer"
    );

    move_hosted(&mut fixture, &mut host, conn, second, (0.0, 0.0));
    fixture.settle(&mut [&mut one, &mut two]).expect("settled");
    assert_eq!(
        shown(&mut fixture),
        key(2),
        "the second slot's bar came under it"
    );
}

/// A decoration edge the policy moves under a still pointer (no motion since, so kokeWM's
/// own shape was not set again: J-4838) holds back no replacing cursor while kokeWM shows
/// no shape of its own: the replacing cursor shows, or the arrow does, never the plain
/// default shape in place of both (J-4597).
#[test]
fn an_edge_the_policy_moves_under_a_still_pointer_leaves_the_replacing_cursor_or_the_arrow() {
    let mut edged = bar(30);
    let top = &mut edged.root.children[0];
    top.role = Some(koke_policy::contract::ui::UiRole::ResizeEdge);
    top.edges = Some(koke_policy::contract::ResizeEdges {
        top: true,
        bottom: false,
        left: false,
        right: false,
    });
    top.edge_band = Some(4);
    let (mut fixture, mut host, conn) = host(vec![(1, edged)]);
    fixture.state_mut().use_cursor_images(
        Box::new(FakeCursorTheme::with(&["default", "n-resize"])),
        24,
    );
    let id = fixture.output_id();
    let (mut client, window) = hosted_window(&mut fixture, &mut host, conn, None, (200.0, 0.0));
    let replacing = image(7, 16, 16);
    declare(
        &mut fixture,
        replacing.clone(),
        cursor(1, CursorScope::Everywhere, CursorForm::Replace, &replacing),
    );
    let arrow = FakeCursorTheme::image("n-resize", 24).pixels;
    let state = |fixture: &mut Fixture| {
        let replaces = fixture
            .state_mut()
            .scene_cursor_decoration(id)
            .is_some_and(|d| d.replaces);
        let arrow_shown = matches!(
            fixture.state_mut().scene_cursor(id),
            Some(crate::elements::scene::SceneCursor::Image(i)) if i.pixels == arrow
        );
        (replaces, arrow_shown)
    };
    fixture.pointer_at(220.0, 2.0);
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(state(&mut fixture), (false, true), "on the edge band");
    fixture.pointer_at(20.0, 2.0);
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(state(&mut fixture), (true, false), "off the window");

    move_hosted(&mut fixture, &mut host, conn, window, (0.0, 0.0));
    fixture.settle(&mut [&mut client]).expect("settled");
    let (replaces, arrow_shown) = state(&mut fixture);
    assert!(
        replaces || arrow_shown,
        "the edge came under the pointer: the replacing cursor or the arrow, not the plain \
         default shape (replaces {replaces}, arrow {arrow_shown})"
    );
}

/// J-4838: a decoration the policy moves under a still pointer has the pointer as one it
/// moved onto would (`refresh_pointer` tells the decorations and sets kokeWM's own shape
/// again when the decoration and part under the pointer change, though the surface under it
/// does not): its edge's arrow shows at once and holds the replacing cursor back; moved off
/// again, the arrow goes and the replacing cursor shows.
#[test]
fn a_decoration_the_policy_moves_under_a_still_pointer_has_the_pointer_at_once() {
    let mut edged = bar(30);
    let top = &mut edged.root.children[0];
    top.role = Some(koke_policy::contract::ui::UiRole::ResizeEdge);
    top.edges = Some(koke_policy::contract::ResizeEdges {
        top: true,
        bottom: false,
        left: false,
        right: false,
    });
    top.edge_band = Some(4);
    let (mut fixture, mut host, conn) = host(vec![(1, edged)]);
    fixture.state_mut().use_cursor_images(
        Box::new(FakeCursorTheme::with(&["default", "n-resize"])),
        24,
    );
    let id = fixture.output_id();
    let (mut client, window) = hosted_window(&mut fixture, &mut host, conn, None, (200.0, 0.0));
    let replacing = image(7, 16, 16);
    declare(
        &mut fixture,
        replacing.clone(),
        cursor(1, CursorScope::Everywhere, CursorForm::Replace, &replacing),
    );
    let arrow = FakeCursorTheme::image("n-resize", 24).pixels;
    let state = |fixture: &mut Fixture| {
        let replaces = fixture
            .state_mut()
            .scene_cursor_decoration(id)
            .is_some_and(|d| d.replaces);
        let arrow_shown = matches!(
            fixture.state_mut().scene_cursor(id),
            Some(crate::elements::scene::SceneCursor::Image(i)) if i.pixels == arrow
        );
        (replaces, arrow_shown)
    };
    fixture.pointer_at(20.0, 2.0);
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(state(&mut fixture), (true, false), "off the window");

    move_hosted(&mut fixture, &mut host, conn, window, (0.0, 0.0));
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(
        state(&mut fixture),
        (false, true),
        "the edge came under the pointer: its arrow"
    );
    move_hosted(&mut fixture, &mut host, conn, window, (200.0, 0.0));
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(
        state(&mut fixture),
        (true, false),
        "the edge went from under it: the replacing cursor"
    );
}

/// A resize that ends on a decoration edge (the button let go with the pointer on the edge
/// band) leaves the replacing cursor or the arrow, never the plain default shape: the grab's
/// end sets kokeWM's own shape again (the wave 4b audit kept the H3 verifier's probe; J-4839).
#[test]
fn a_resize_that_ends_on_an_edge_leaves_the_replacing_cursor_or_the_arrow() {
    let mut edged = bar(30);
    let top = &mut edged.root.children[0];
    top.role = Some(koke_policy::contract::ui::UiRole::ResizeEdge);
    top.edges = Some(koke_policy::contract::ResizeEdges {
        top: true,
        bottom: false,
        left: false,
        right: false,
    });
    top.edge_band = Some(4);
    let (mut fixture, mut host, conn) = host(vec![(1, edged)]);
    fixture.state_mut().use_cursor_images(
        Box::new(FakeCursorTheme::with(&["default", "n-resize"])),
        24,
    );
    let id = fixture.output_id();
    let (mut client, _window) = hosted_window(&mut fixture, &mut host, conn, None, (200.0, 0.0));
    let replacing = image(7, 16, 16);
    declare(
        &mut fixture,
        replacing.clone(),
        cursor(1, CursorScope::Everywhere, CursorForm::Replace, &replacing),
    );
    let arrow = FakeCursorTheme::image("n-resize", 24).pixels;
    let state = |fixture: &mut Fixture| {
        let replaces = fixture
            .state_mut()
            .scene_cursor_decoration(id)
            .is_some_and(|d| d.replaces);
        let arrow_shown = matches!(
            fixture.state_mut().scene_cursor(id),
            Some(crate::elements::scene::SceneCursor::Image(i)) if i.pixels == arrow
        );
        (replaces, arrow_shown)
    };
    fixture.pointer_at(220.0, 2.0);
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(state(&mut fixture), (false, true), "on the edge band");

    fixture.button(BTN_LEFT, true);
    fixture.settle(&mut [&mut client]).expect("settled");
    fixture.pointer_at(220.0, 40.0);
    fixture.settle(&mut [&mut client]).expect("settled");
    fixture.pointer_at(220.0, 2.0);
    fixture.settle(&mut [&mut client]).expect("settled");
    fixture.button(BTN_LEFT, false);
    fixture.settle(&mut [&mut client]).expect("settled");
    let (replaces, arrow_shown) = state(&mut fixture);
    assert!(
        replaces || arrow_shown,
        "the resize ended on the edge: the replacing cursor or the arrow, not the plain \
         default shape (replaces {replaces}, arrow {arrow_shown})"
    );
}

/// J-4839 without its `overridden` term (FX5A's verifier): the policy ends a resize begun on a
/// decoration edge (`CancelInteractive`) while the pointer still holds the button on that
/// edge. The move's end lets kokeWM's own shape go; the replacing cursor or the arrow shows
/// all the same, never the plain default shape, before and after the button goes up.
#[test]
fn a_resize_the_policy_cancels_on_an_edge_leaves_the_replacing_cursor_or_the_arrow() {
    let mut edged = bar(30);
    let top = &mut edged.root.children[0];
    top.role = Some(koke_policy::contract::ui::UiRole::ResizeEdge);
    top.edges = Some(koke_policy::contract::ResizeEdges {
        top: true,
        bottom: false,
        left: false,
        right: false,
    });
    top.edge_band = Some(4);
    let (mut fixture, mut host, conn) = host(vec![(1, edged)]);
    fixture.state_mut().use_cursor_images(
        Box::new(FakeCursorTheme::with(&["default", "n-resize"])),
        24,
    );
    let id = fixture.output_id();
    let (mut client, window) = hosted_window(&mut fixture, &mut host, conn, None, (200.0, 0.0));
    let replacing = image(7, 16, 16);
    declare(
        &mut fixture,
        replacing.clone(),
        cursor(1, CursorScope::Everywhere, CursorForm::Replace, &replacing),
    );
    let arrow = FakeCursorTheme::image("n-resize", 24).pixels;
    let state = |fixture: &mut Fixture| {
        let replaces = fixture
            .state_mut()
            .scene_cursor_decoration(id)
            .is_some_and(|d| d.replaces);
        let arrow_shown = matches!(
            fixture.state_mut().scene_cursor(id),
            Some(crate::elements::scene::SceneCursor::Image(i)) if i.pixels == arrow
        );
        (replaces, arrow_shown)
    };
    fixture.pointer_at(220.0, 2.0);
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(state(&mut fixture), (false, true), "on the edge band");

    fixture.button(BTN_LEFT, true);
    fixture.settle(&mut [&mut client]).expect("settled");
    fixture.pointer_at(220.0, 40.0);
    fixture.settle(&mut [&mut client]).expect("settled");
    fixture.pointer_at(220.0, 2.0);
    fixture.settle(&mut [&mut client]).expect("settled");
    host.send(FromPolicy::Commands(vec![Command::CancelInteractive {
        id: window,
    }]));
    assert!(fixture.state_mut().policy_readable(conn));
    fixture.settle(&mut [&mut client]).expect("settled");
    let (replaces, arrow_shown) = state(&mut fixture);
    assert!(
        replaces || arrow_shown,
        "the policy ended the resize on the edge: the replacing cursor or the arrow, not the \
         plain default shape (replaces {replaces}, arrow {arrow_shown})"
    );
    fixture.button(BTN_LEFT, false);
    fixture.settle(&mut [&mut client]).expect("settled");
    let (replaces, arrow_shown) = state(&mut fixture);
    assert!(
        replaces || arrow_shown,
        "the button went up on the edge (replaces {replaces}, arrow {arrow_shown})"
    );
}

// --- The trees the contract takes (cp-m6-4-review I2-1, I2-2; WS). ---

/// A `side` px box filled red, of `id` over `children`.
fn filled(
    id: u32,
    side: (f32, f32),
    children: Vec<koke_policy::contract::ui::UiNode>,
) -> koke_policy::contract::ui::UiNode {
    use koke_policy::contract::ui::{UiFill, UiLength, UiNode, UiStyle};
    UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(side.0)),
            height: Some(UiLength::Px(side.1)),
            fill: Some(UiFill::Solid(0xFF00_00FF)),
            ..UiStyle::default()
        }),
        children,
        ..UiNode::new(UiNodeId(id))
    }
}

/// The policy declares a replacing cursor of the tree `root` everywhere, as kokeWM takes a
/// batch's (the contract's checks, then the app's look); `None` if the app makes no look.
fn declare_tree(
    fixture: &mut Fixture,
    root: koke_policy::contract::ui::UiNode,
) -> Result<(), super::look::NoLook> {
    use koke_policy::contract::{CursorDecl, CursorLook};
    let (root, _) =
        koke_policy::ui::check::cursor_tree(root, false).expect("the contract takes it");
    let decl = CursorDecl {
        look: CursorLook::Tree(Box::new(root)),
        hotspot: PolicyPoint { x: 0.0, y: 0.0 },
        scope: CursorScope::Everywhere,
        form: CursorForm::Replace,
        brightness: 1.0,
        live: None,
    };
    let cursor = CursorDeclaration::of(CursorId(1), &decl)?;
    fixture
        .state_mut()
        .declare_policy_cursor(cursor)
        .expect("declared");
    Ok(())
}

/// cp-m6-4-review I2-1: a tree the contract takes is drawn whatever its ids and depth: one of
/// the ids the look's own frame took (u32::MAX − 1 and u32::MAX), and a chain 64 deep (the
/// contract's and koke-ui's depth), from the declaration to the outputs' scene.
#[test]
fn a_tree_the_contract_takes_is_drawn_whatever_its_ids_and_depth() {
    let ids = filled(
        u32::MAX - 1,
        (16.0, 16.0),
        vec![filled(u32::MAX, (8.0, 8.0), vec![])],
    );
    let mut deep = filled(64, (16.0, 16.0), Vec::new());
    for id in (1..64).rev() {
        deep = filled(id, (16.0, 16.0), vec![deep]);
    }
    for (what, root) in [("the frame's ids", ids), ("a chain 64 deep", deep)] {
        let mut fixture = with_theme(Fixture::new().expect("a fixture"));
        let id = fixture.output_id();
        let declared = declare_tree(&mut fixture, root);
        assert!(declared.is_ok(), "{what}: {declared:?}");
        fixture.pointer_at(100.0, 100.0);
        let shown = fixture.state_mut().scene_cursor_decoration(id);
        assert!(
            shown.is_some_and(|s| s.replaces && place(&s) == ((100.0, 100.0), (16.0, 16.0))),
            "{what}: drawn as a 16 px box at the pointer"
        );
    }
}

/// cp-m6-4-review I2-2: a tree's cursor is its own logical size on every output, whatever
/// its raster's rounding: 200 x 100 at scales 1 and 3 (whose raster, at most 256 px a side, is
/// 255 x 127 at 153/120), 25 x 25 at 1.25 (a 31 px raster). The scene carries the logical
/// rectangle and the raster apart; the draw path stretches the raster over the rectangle at
/// the output's scale (`elements::overlay`'s `policy_cursor_piece`: 600 x 300 px at 3).
#[test]
fn a_trees_cursor_is_its_own_size_at_every_scale() {
    use crate::testkit::fixture::OutputSpec;
    for (scale, side, raster) in [
        (120, (200.0, 100.0), (200, 100)),
        (360, (200.0, 100.0), (255, 127)),
        (150, (25.0, 25.0), (31, 31)),
    ] {
        let mut fixture = with_theme(
            Fixture::with_outputs(&[OutputSpec {
                mode: (3840, 2400),
                scale,
            }])
            .expect("a fixture"),
        );
        let id = fixture.output_id();
        declare_tree(&mut fixture, filled(1, side, Vec::new())).expect("a look");
        fixture.pointer_at(100.0, 100.0);
        let shown = fixture
            .state_mut()
            .scene_cursor_decoration(id)
            .expect("drawn");
        assert_eq!(
            place(&shown),
            ((100.0, 100.0), (side.0 as f64, side.1 as f64)),
            "at {scale}/120"
        );
        assert_eq!(
            (shown.picture.size.w(), shown.picture.size.h()),
            raster,
            "the raster at {scale}/120, apart from the rectangle"
        );
    }
}

/// A 30 px bar (node 2, no role) of two role-less boxes 30 px wide, A (node 5) and B
/// (node 6), over the client area (node 4): both are the title bar's part. The pointer's X
/// across A drives A's offset (-1..1 to -8..8 px).
fn two_boxes() -> UiDecoration {
    use koke_policy::contract::ui::{
        UiBindTarget, UiBinding, UiDirection, UiInputComponent, UiInteraction, UiLength, UiMap,
        UiNode, UiStage, UiStyle,
    };
    let boxed = |id: u32| UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(30.0)),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(id))
    };
    let mut a = boxed(5);
    a.bindings = vec![UiBinding {
        target: UiBindTarget::OffsetX,
        source: UiInteraction::Pointer,
        component: UiInputComponent::X,
        stages: vec![UiStage::Map(UiMap {
            in0: -1.0,
            in1: 1.0,
            out0: -8.0,
            out1: 8.0,
        })],
        mix_to: 0,
        chase: None,
        spin_back: None,
        spin_back_ms_per_degree: 0.0,
    }];
    let mut decoration = bar(30);
    let bar = &mut decoration.root.children[0];
    bar.role = None;
    bar.children = vec![a, boxed(6)];
    if let Some(style) = bar.style.as_mut() {
        style.direction = Some(UiDirection::Row);
    }
    decoration
}

/// The kokeWM id of the host's `window`.
fn window_id(fixture: &Fixture, window: PolicyWindowId) -> crate::wm::WindowId {
    fixture
        .state()
        .windows()
        .world()
        .windows
        .iter()
        .find(|w| policy_window(w.id) == window)
        .expect("the window")
        .id
}

/// The X offset `id`'s decoration draws node `node` at now (0: as declared).
fn drawn_offset_x(fixture: &Fixture, id: crate::wm::WindowId, node: u32) -> f64 {
    use koke_time::Clock as _;
    use koke_ui::{Animator, Look, NodeId};
    struct Probe<'a>(&'a dyn Animator, NodeId, std::cell::RefCell<Option<Look>>);
    impl Animator for Probe<'_> {
        fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
            let drawn = self.0.look(node, target);
            if node == self.1 {
                *self.2.borrow_mut() = Some(drawn.clone().unwrap_or_else(|| target.clone()));
            }
            drawn
        }
    }
    let now = crate::app::clock::MonotonicClock.now();
    let drawn = fixture
        .state()
        .decoration_drawn(id, now)
        .expect("a tree's decoration");
    let Some(motion) = drawn.motion.as_ref() else {
        return 0.0;
    };
    let probe = Probe(motion, NodeId(node), std::cell::RefCell::new(None));
    let _scene = drawn.revision.scene_with(&probe);
    probe
        .2
        .into_inner()
        .map_or(0.0, |look| f64::from(look.offset.x))
}

/// CP-M6-R R3-2 (J-4865's known limit, (c)): the policy moves a window under a still pointer
/// from role-less box A to role-less box B of the same bar (one window, one part: the title
/// bar's): the hover follows to B at once, as a motion there would.
#[test]
fn a_still_pointer_s_hover_follows_from_one_box_to_another_of_the_same_part() {
    let (mut fixture, mut host, conn) = host(vec![(1, two_boxes())]);
    let (mut client, window) = hosted_window(&mut fixture, &mut host, conn, None, (30.0, 0.0));
    let id = window_id(&fixture, window);
    // 15 px into the frame: on A.
    fixture.pointer_at(45.0, 10.0);
    fixture.settle(&mut [&mut client]).expect("settled");
    let hovered = fixture.state().decoration_hovered(id);
    assert!(
        hovered.contains(&koke_ui::NodeId(5)) && !hovered.contains(&koke_ui::NodeId(6)),
        "on A: {hovered:?}"
    );
    move_hosted(&mut fixture, &mut host, conn, window, (0.0, 0.0));
    fixture.settle(&mut [&mut client]).expect("settled");
    let hovered = fixture.state().decoration_hovered(id);
    assert!(
        hovered.contains(&koke_ui::NodeId(6)) && !hovered.contains(&koke_ui::NodeId(5)),
        "the window moved B under the pointer: {hovered:?}"
    );
}

/// CP-M6-R R3-2 (J-4865 (c)): the policy moves a window a few px under a still pointer that
/// stays on the same node: the playback hears the pointer's new point in the window (A's
/// pointer-bound offset follows it), as a motion there would.
#[test]
fn a_still_pointer_s_point_in_a_window_the_policy_moves_reaches_the_playback() {
    let (mut fixture, mut host, conn) = host(vec![(1, two_boxes())]);
    let (mut client, window) = hosted_window(&mut fixture, &mut host, conn, None, (30.0, 0.0));
    let id = window_id(&fixture, window);
    // 10 px into A (its center 15, its half 15): (10 - 15) / 15 * 8.
    fixture.pointer_at(40.0, 10.0);
    fixture.settle(&mut [&mut client]).expect("settled");
    let before = drawn_offset_x(&fixture, id, 5);
    assert!((before + 8.0 / 3.0).abs() < 1e-3, "-8/3: {before}");
    // 15 px into A: its center.
    move_hosted(&mut fixture, &mut host, conn, window, (25.0, 0.0));
    fixture.settle(&mut [&mut client]).expect("settled");
    let after = drawn_offset_x(&fixture, id, 5);
    assert!(
        after.abs() < 1e-3,
        "the playback has the pointer at A's center now: {after}"
    );
}
