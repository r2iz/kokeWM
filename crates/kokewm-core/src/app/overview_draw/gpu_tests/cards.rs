// SPDX-License-Identifier: GPL-3.0-or-later
//! K3's L3 (judgment-log 142, S5: T3.5–T3.8; feature `gpu-tests`, run through
//! `scripts/check-gpu.sh`): an overview's cards carry their windows' decorations on the GPU,
//! read back by an independent device. Chapter 139's desk: a white window framed in opaque
//! red casting a dark drop shadow (`bent::testing::framed_casting`), on a declared mode's
//! opaque `#1A1A1AFF`, at the scales 1 and 1.5 (the user's DP-2).
//!
//! - T3.5: a WINDOW card at half size shows the window's frame, its band where the frame's
//!   map puts it (within a pixel), the shadow cut at the card; for a window the frame drew and
//!   for a minimized one (pieces made where it rests). A GROUP tile shows the frame and its
//!   shadow.
//! - T3.6: a window the client decorates, one whose decoration draws nothing and one whose
//!   surfaces need color adaptation (PQ) keep content cards (their surfaces alone, resting on
//!   their geometry); no decorated layer is leased for them, and the decorated two say why
//!   once (DEBUG).
//! - T3.7: a glass decoration's card shows its tint and no blur: the output blurs no glass for
//!   it (shown or minimized).
//! - T3.8: a card's decorated layer and thumbnail go back to the pool once no mode shows and
//!   the layers' maintenance ran.
//!
//! The GPU measure of review finding 8 and D11/D17 (judgment-log 142.1: J-10683, J-10723,
//! J-10729; recorded, not a gate: J-6105) is here too: decorated cards on DP-2's 3840x2160 at
//! 1.5 against the Layer and MipGen budgets (ADR-027 decision 12), the user's shape (10 cards
//! and a veil over the 6 windows of the workspace shown) over repeated opens with a focus
//! change at the choice, and the default expo over 40 decorated windows in 12 workspaces;
//! each also with the clients decorating the windows (raw cards, as before K3) as the
//! baseline. Both are ignored (judgment-log 142.6, J-10790: the heaviest GPU tenants of the
//! branch stay out of every gate set): run them on purpose, one at a time, with
//! `--run-ignored only`, under the GPU rules.

use std::rc::Rc;
use std::time::Duration;

use koke_geom::{GlobalLogical, Homography, OutputPhysical, Point, Rect, Scale120};
use koke_gpu::census_keys::IMAGE_LAYER;
use koke_render::reference::Image8;
use koke_render::{FrameTimes, PassTimes};
use koke_time::{Clock as _, MonoTime};
use koke_ui::{Color, Shadow};
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use super::{BACKGROUND, after, close, grouped, open};
use crate::app::clock::MonotonicClock;
use crate::app::effects::{BudgetMonitor, PassEffects, PassKind, Submission};
use crate::app::overview::declared::check::DeclaredMode;
use crate::app::overview::declared::mode::{Source, Template, View};
use crate::app::overview_draw::tests::modes::{Look, mode, rect, template, unit_onto};
use crate::app::policy::bridge::Effect;
use crate::app::ui::paint::decorations::UiShows;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::ui_clock::{CpuTime as _, ThreadCpu};
use crate::app::window_layers::bent::testing::{INSETS, framed_casting};
use crate::elements::declared::{NodeContent, NodePicture};
use crate::elements::scene::{SceneSnapshot, SceneThumbnail};
use crate::testkit::client::{
    ClientToplevel, DecorationMode, ParamsRequest, ShmContents, TestClient,
};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::input_codes::{KEY_E, KEY_ESC, KEY_LEFTMETA};
use crate::testkit::log_capture::capture;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The desk: 256 × 160 logical px (chapter 139's).
const DESK: (i32, i32) = (256, 160);
/// The windows' client area: white, 64 × 48.
const WINDOW: (i32, i32) = (64, 48);
/// Where the decorated window's frame rests: its client's corner (the theme's insets in) on
/// whole physical px at the scales 1 and 1.5.
const AT: (f64, f64) = (61.0, 24.0);
/// Where a card's corner is drawn (logical px of the output: whole physical px at 1 and 1.5).
const CARD: (f64, f64) = (160.0, 40.0);
/// The message of the DEBUG line of a decorated window whose card goes without its decoration.
const UNDRESSED: &str = "a decorated window's card shows it without its decoration";

/// The fixture on a desk of [`DESK`] at `scale`, the heavy effects' trials bypassed.
fn desk(test: &str, scale: Scale120) -> GpuFixture {
    let mut gpu = GpuFixture::new(test);
    gpu.fixture().bypass_trial_markers();
    let k = scale.as_f64();
    let (w, h) = (f64::from(DESK.0) * k, f64::from(DESK.1) * k);
    gpu.set_output(w as i32, h as i32, scale);
    gpu
}

/// The decoration of a `WINDOW` window inside the theme's insets: an opaque red frame casting
/// a dark drop shadow 8 px down (black at ¾, radius 4), its top band 28 logical px (D16: a
/// band a half-size card shows pure).
fn red_framed() -> UiSceneRevision {
    let shadow = Shadow {
        color: Color(0x0000_00C0),
        radius: 4.0,
        offset_x: 0.0,
        offset_y: 8.0,
        spread: 0.0,
        blend: None,
    };
    framed_casting(
        (WINDOW.0 as u32, WINDOW.1 as u32),
        Color(0xFF00_00FF),
        None,
        vec![shadow],
    )
}

/// Maps a white `WINDOW` window of `client`, decorated by kokeWM (`Some`: its draw path showing
/// that decoration, published as the UI drive would) or by itself (`None`), its frame resting
/// at [`AT`]; its toplevel and id.
fn map(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    decoration: Option<UiSceneRevision>,
) -> (ClientToplevel, WindowId) {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    let mode = match decoration {
        Some(_) => DecorationMode::Server,
        None => DecorationMode::Client,
    };
    client.decorate(toplevel, Some(mode)).expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let (width, height) = WINDOW;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("mapped");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let state = gpu.fixture().state_mut();
    let id = state.windows().focus().expect("the new window");
    if let Some(decoration) = decoration {
        state
            .ui_paint
            .published(id, Some(UiShows::Decoration(decoration)));
    }
    let size = state.windows().rect(id).expect("its frame").size();
    let frame = Rect::new(koke_geom::Point::new(AT.0, AT.1), size).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(id, frame)));
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    (toplevel, id)
}

/// Minimizes `toplevel` (window `id`), its draw path showing `decoration` again (the UI drive
/// publishes the window's decoration anew at its change of state: without a host, the
/// emergency frame), and draws the desktop without it.
fn minimize(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    id: WindowId,
    decoration: UiSceneRevision,
) {
    client.set_minimized(toplevel).expect("a request");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    gpu.fixture()
        .state_mut()
        .ui_paint
        .published(id, Some(UiShows::Decoration(decoration)));
    gpu.present();
    gpu.read_output();
}

/// Window `id`'s frame.
fn frame_of(gpu: &mut GpuFixture, id: WindowId) -> Rect<f64, GlobalLogical> {
    gpu.fixture().state().windows().rect(id).expect("its frame")
}

/// Where a card of a window of `frame` at half its size is drawn on an output of `scale`
/// (physical px), its corner at [`CARD`].
fn half_card(frame: Rect<f64, GlobalLogical>, scale: Scale120) -> Rect<f64, OutputPhysical> {
    let k = scale.as_f64();
    rect(
        CARD.0 * k,
        CARD.1 * k,
        frame.width() * k / 2.0,
        frame.height() * k / 2.0,
    )
}

/// A mode of the output's windows, each drawn by a WINDOW node onto `card`.
fn card_mode(card: Rect<f64, OutputPhysical>) -> Rc<DeclaredMode> {
    mode(
        Source::OutputWindows,
        vec![template(View::Window, true, 0)],
        &[Look::once(unit_onto(card))],
    )
}

/// A mode of the groups, each drawn by a GROUP node onto `tile` (the output's whole clip).
fn tile_mode(tile: Rect<f64, OutputPhysical>) -> Rc<DeclaredMode> {
    mode(
        Source::GroupGrid,
        vec![template(View::Group, true, 0)],
        &[Look::once(unit_onto(tile))],
    )
}

/// Opens `mode` and draws its first frame (a card's layer and thumbnail are drawn in its
/// submission); the scene as the runtime prepared it, and the output read back.
fn shown(gpu: &mut GpuFixture, mode: Rc<DeclaredMode>) -> (SceneSnapshot, Image8) {
    open(gpu, mode);
    let scene = gpu.present_prepared_at(after(MonotonicClock.now(), 20));
    (scene, gpu.read_output())
}

/// Closes the open mode and draws a frame without it (its thumbnails let go).
fn closed(gpu: &mut GpuFixture) {
    close(gpu);
    assert!(gpu.present_at(after(MonotonicClock.now(), 20)), "a frame");
    gpu.read_output();
    assert_eq!(gpu.thumbnails_kept(), 0, "let go once the mode closed");
}

/// The pictures `scene`'s declared mode draws, node by node, window by window.
fn pictures(scene: &SceneSnapshot) -> Vec<Option<NodePicture>> {
    let Some(declared) = scene.declared.as_ref() else {
        return Vec::new();
    };
    (declared.nodes.iter())
        .flat_map(|node| match &node.content {
            NodeContent::Thumbnails { windows, .. } => windows.as_slice(),
            NodeContent::Face { .. } => &[],
        })
        .map(|w| w.picture.clone())
        .collect()
}

/// The thumbnails `scene`'s declared mode draws, node by node, window by window (none for a
/// picture of another kind).
fn thumbnails(scene: &SceneSnapshot) -> Vec<Option<SceneThumbnail>> {
    assert!(scene.declared.is_some(), "the declared mode");
    (pictures(scene).into_iter())
        .map(|p| p.and_then(|p| p.thumbnail().cloned()))
        .collect()
}

/// The pixel of `image` at physical (`x`, `y`): its R, G, B and A.
fn px(image: &Image8, x: f64, y: f64) -> [u8; 4] {
    image.rgba(x as u32, y as u32)
}

fn red(p: [u8; 4]) -> bool {
    p[0] > 128 && p[1] < 100 && p[2] < 100
}

fn white(p: [u8; 4]) -> bool {
    p[0] > 128 && p[1] > 128 && p[2] > 128
}

/// Whether `p` is the mode's background within `by`.
fn background(p: [u8; 4], by: u8) -> bool {
    p[..3].iter().all(|&c| c.abs_diff(BACKGROUND) <= by)
}

/// The first row of `rows` at column `x` whose pixel `hit`s.
fn first_row(
    image: &Image8,
    x: f64,
    rows: std::ops::Range<u32>,
    hit: impl Fn([u8; 4]) -> bool,
) -> Option<u32> {
    rows.into_iter().find(|&y| hit(image.rgba(x as u32, y)))
}

/// The first column of `columns` on row `y` whose pixel `hit`s.
fn first_column(
    image: &Image8,
    y: f64,
    columns: std::ops::Range<u32>,
    hit: impl Fn([u8; 4]) -> bool,
) -> Option<u32> {
    columns.into_iter().find(|&x| hit(image.rgba(x, y as u32)))
}

/// Asserts that `found` (a pixel's index) lies within a pixel of `edge` (physical px).
fn within_a_pixel(found: Option<u32>, edge: f64, what: &str) {
    let found = found.unwrap_or_else(|| panic!("{what}: not found near {edge}"));
    assert!(
        (f64::from(found) - edge).abs() <= 1.0,
        "{what}: at {found}, the frame's map puts it at {edge}"
    );
}

/// T3.5's checks of a WINDOW card at `card` (physical) of a window of `frame` (logical): the
/// band red, its top, left and right edges and its bottom (the client's top) where the frame's
/// map puts them within a pixel, the client white, and just below the card the background
/// (the shadow is cut at the card).
fn card_shows_the_frame(
    image: &Image8,
    card: Rect<f64, OutputPhysical>,
    frame: Rect<f64, GlobalLogical>,
    what: &str,
) {
    let mid_x = card.left() + card.width() / 2.0;
    let band = INSETS.top as f64 / frame.height() * card.height();
    let band_y = card.top() + band / 2.0;
    let p = px(image, mid_x, band_y);
    assert!(
        red(p) && p[0] > 240 && p[1] < 16,
        "{what}: the band is red: {p:?}"
    );
    let around = |at: f64| (at - 6.0).max(0.0) as u32..(at + 6.0) as u32;
    within_a_pixel(
        first_row(image, mid_x, around(card.top()), red),
        card.top(),
        &format!("{what}: the band's top"),
    );
    within_a_pixel(
        first_row(image, mid_x, around(card.top() + band), white),
        card.top() + band,
        &format!("{what}: the band's bottom (the client's top)"),
    );
    within_a_pixel(
        first_column(image, band_y, around(card.left()), red),
        card.left(),
        &format!("{what}: the band's left edge"),
    );
    within_a_pixel(
        first_column(image, band_y, around(card.right()), |p| !red(p)),
        card.right(),
        &format!("{what}: the band's right edge"),
    );
    let client = px(
        image,
        mid_x,
        card.top() + band + (card.height() - band) / 2.0,
    );
    assert!(white(client), "{what}: the client is white: {client:?}");
    for below in [2.0, 4.0] {
        let p = px(image, mid_x, card.bottom().floor() + below);
        assert!(
            background(p, 2),
            "{what}: {below} px below the card is the background, the shadow cut: {p:?}"
        );
    }
}

/// T3.5 (judgment-log 142, K3; D16): an overview's card shows its window's frame on the GPU,
/// at the scales 1 and 1.5. A WINDOW card at half its window's size (its thumbnail sampled
/// 1:1): the 28 px band red, where the frame's map puts it within a pixel (its top, its left
/// and right edges, its bottom where the white client starts), and just below the card the
/// mode's background (the shadow cut at the card); for a window the frame drew (the frame's
/// own pieces) and for the same window minimized (pieces made where it rests). A GROUP tile of
/// the output at half size shows the frame and its shadow below it.
#[test]
fn a_declared_card_shows_its_windows_frame_on_the_gpu() {
    for wire in [120, 180] {
        let scale = Scale120::from_wire(wire).expect("a scale");
        shows_its_frame_at(scale, wire);
    }
}

fn shows_its_frame_at(scale: Scale120, wire: u32) {
    let k = scale.as_f64();
    let mut gpu = desk(
        &format!("a_declared_card_shows_its_windows_frame_on_the_gpu_{wire}"),
        scale,
    );
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id) = map(&mut gpu, &mut client, Some(red_framed()));
    grouped(&mut gpu, 1, 1, &[(id, 1)]);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "the desktop");
    gpu.read_output();
    let frame = frame_of(&mut gpu, id);
    let card = half_card(frame, scale);

    let (_, image) = shown(&mut gpu, card_mode(card));
    assert_eq!(gpu.thumbnails_kept(), 1, "{wire}: its card");
    card_shows_the_frame(&image, card, frame, &format!("{wire}: shown"));
    closed(&mut gpu);

    let (w, h) = (f64::from(DESK.0) * k, f64::from(DESK.1) * k);
    let (_, image) = shown(&mut gpu, tile_mode(rect(0.0, 0.0, w / 2.0, h / 2.0)));
    let tiled = |x: f64, y: f64| (x * k / 2.0, y * k / 2.0);
    let mid_x = frame.left() + frame.width() / 2.0;
    let (x, y) = tiled(mid_x, frame.top() + 14.0);
    let band = px(&image, x, y);
    assert!(red(band), "{wire}: the tile shows the frame: {band:?}");
    let (x, top) = tiled(mid_x, frame.top());
    within_a_pixel(
        first_row(&image, x, (top - 6.0) as u32..(top + 6.0) as u32, red),
        top,
        &format!("{wire}: the tile's frame's top"),
    );
    let (x, y) = tiled(mid_x, frame.bottom() + 5.0);
    let shadow = px(&image, x, y);
    assert!(
        shadow[0].saturating_add(8) < BACKGROUND && shadow[0].abs_diff(shadow[1]) <= 2,
        "{wire}: the tile shows the shadow below the frame: {shadow:?}"
    );
    closed(&mut gpu);

    minimize(&mut gpu, &mut client, toplevel, id, red_framed());
    let (_, image) = shown(&mut gpu, card_mode(card));
    card_shows_the_frame(&image, card, frame, &format!("{wire}: minimized"));
    closed(&mut gpu);

    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

#[test]
fn a_cube_face_shows_the_turned_windows_frame_on_the_gpu() {
    let mut gpu = desk(
        "a_cube_face_shows_the_turned_windows_frame_on_the_gpu",
        Scale120::ONE,
    );
    let mut client = gpu.fixture().connect().expect("a client");
    let (top, id) = map(&mut gpu, &mut client, Some(red_framed()));
    grouped(&mut gpu, 1, 1, &[(id, 1)]);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "the desktop");
    gpu.read_output();

    let frame = frame_of(&mut gpu, id);
    let fx = gpu.fixture().state_mut().fx_mut();
    fx.set_rotation(id, std::f64::consts::PI);
    fx.set_tilt(id, crate::fx::Tilt::default().rotated(1.0, 0.0));
    let face = rect(128.0, 0.0, 128.0, 80.0);
    let cube = mode(
        Source::GroupRow,
        vec![template(View::Group, true, 0)],
        &[Look::once(unit_onto(face))],
    );
    let (_, image) = shown(&mut gpu, cube);
    let pixel = |x, y| px(&image, face.left() + x / 2.0, y / 2.0);
    let x = frame.left() + frame.width() / 2.0;
    let y = frame.bottom() - 14.0;
    assert!(red(pixel(x, y)), "the half-turn moved the title bar down");
    assert!(white(pixel(x, frame.top() + 14.0)), "the client above it");
    assert_eq!(
        pixel(x + 27.0, y),
        [0, 0, 0, 255],
        "the tilt narrowed the bar"
    );
    closed(&mut gpu);
    finish(gpu, client, vec![(top, id)]);
}

/// A window of T3.6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Content {
    /// The client decorates it.
    ClientSide,
    /// kokeWM decorates it with a tree that draws nothing (no insets, nothing painted).
    DrawsNothing,
    /// kokeWM decorates it in red, its surface tagged PQ on BT.2020 (a managed decode).
    ColorManaged,
}

/// A decoration of a `WINDOW` window that draws nothing: no insets, nothing painted.
fn borderless() -> UiSceneRevision {
    use std::sync::Arc;

    use koke_ui::{
        Combination, Content, Decoration, Direction, FixedAdvance, Insets, LayoutInput, Node,
        PointerState, Selection, Style, Tree, WindowFacts, WindowSize, layout,
    };

    let area = Node::new(4, Content::ClientArea).with_style(Style {
        grow: Some(1.0),
        ..Style::default()
    });
    let root = Node::boxed(1, vec![area]).with_style(Style {
        direction: Some(Direction::Column),
        ..Style::default()
    });
    let tree = Arc::new(
        Tree::new(Decoration {
            insets: Insets::default(),
            root,
            ..Decoration::default()
        })
        .expect("a tree"),
    );
    let facts = WindowFacts::default();
    let selection = Selection::new(&tree, Combination(0), &PointerState::default());
    let input = LayoutInput::new(
        &tree,
        &selection,
        &facts,
        WindowSize {
            width: WINDOW.0 as u32,
            height: WINDOW.1 as u32,
        },
        &FixedAdvance::default(),
    );
    UiSceneRevision::new(tree, selection, layout(&input), &facts)
}

/// T3.6 (judgment-log 142, K3): a window the client decorates, one whose decoration draws
/// nothing in an image, and one whose surface needs color adaptation keep content cards on the
/// GPU: the card's thumbnail rests on the window's geometry (its surfaces alone), no decorated
/// layer is leased for it, the color-managed window's card shows the mode's background where
/// its band would be (and its client), and each decorated one says once why its card goes
/// without its decoration.
#[test]
fn undecorated_and_color_managed_windows_keep_content_cards_on_the_gpu() {
    for content in [
        Content::ClientSide,
        Content::DrawsNothing,
        Content::ColorManaged,
    ] {
        content_card(content);
    }
}

fn content_card(content: Content) {
    let mut gpu = desk(
        &format!("undecorated_and_color_managed_windows_keep_content_cards_on_the_gpu_{content:?}"),
        Scale120::ONE,
    );
    let mut client = gpu.fixture().connect().expect("a client");
    let decoration = match content {
        Content::ClientSide => None,
        Content::DrawsNothing => Some(borderless()),
        Content::ColorManaged => Some(red_framed()),
    };
    let manager = (content == Content::ColorManaged)
        .then(|| client.bind_color_manager(2).expect("a manager"));
    let (toplevel, id) = map(&mut gpu, &mut client, decoration);
    if let Some(manager) = manager {
        let creator = client.create_params(manager).expect("a creator");
        for request in [
            ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
            ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
        ] {
            client.params(creator, request).expect("a request");
        }
        let pq = client.create_from_params(creator).expect("a create");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        client
            .set_image_description(manager, toplevel, pq)
            .expect("tagged");
        client.commit(toplevel).expect("the description");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    }
    assert!(gpu.present(), "the desktop");
    gpu.read_output();
    let frame = frame_of(&mut gpu, id);
    let card = half_card(frame, Scale120::ONE);

    let ((scene, image), logged) = capture(|| shown(&mut gpu, card_mode(card)));
    let window = (gpu.fixture().state().windows().get(id))
        .expect("the window")
        .window()
        .clone();
    let [Some(thumbnail)] = &thumbnails(&scene)[..] else {
        panic!("{content:?}: its card's thumbnail");
    };
    let geometry = window.geometry();
    let declared = scene.declared.as_ref().expect("the mode");
    let NodeContent::Thumbnails { windows, .. } = &declared.nodes[0].content else {
        panic!("{content:?}: a card");
    };
    let loc = windows[0].loc;
    let rest = thumbnail.rest;
    assert!(
        (rest.left() - loc.x()).abs() < 1e-6
            && (rest.top() - loc.y()).abs() < 1e-6
            && (rest.width() - f64::from(geometry.size.w)).abs() < 1e-6
            && (rest.height() - f64::from(geometry.size.h)).abs() < 1e-6,
        "{content:?}: its surfaces alone, resting on its geometry: {rest:?} at {loc:?}"
    );
    assert!(
        !gpu.holds_decorated_layer(&window),
        "{content:?}: no decorated layer leased"
    );
    let told = logged.lines(UNDRESSED);
    let why = match content {
        Content::ClientSide => None,
        Content::DrawsNothing => Some("its decoration draws nothing in an image"),
        Content::ColorManaged => Some("its surfaces need color adaptation"),
    };
    match why {
        None => assert!(told.is_empty(), "{content:?}: not decorated: {told:?}"),
        Some(why) => {
            assert_eq!(told.len(), 1, "{content:?}: told once");
            assert_eq!(told[0].field("why"), Some(why), "{content:?}");
        }
    }
    if content == Content::ColorManaged {
        let mid_x = card.left() + card.width() / 2.0;
        let band = INSETS.top as f64 / frame.height() * card.height();
        let p = px(&image, mid_x, card.top() + band / 2.0);
        assert!(background(p, 2), "{content:?}: no band on its card: {p:?}");
        let p = px(
            &image,
            mid_x,
            card.top() + band + (card.height() - band) / 2.0,
        );
        assert!(
            !background(p, 8),
            "{content:?}: its client on its card: {p:?}"
        );
    }
    closed(&mut gpu);

    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// The glass counts of the fixture's output, as its frames told them.
fn glass_counts(gpu: &mut GpuFixture) -> (u64, u64, u64) {
    let output = gpu.fixture().output_id();
    let told = gpu.fixture().state().blur_status();
    let stats = (told.iter())
        .find(|(o, _)| *o == output)
        .map(|(_, s)| s.glass)
        .unwrap_or_default();
    (stats.runs, stats.reuses, stats.kept)
}

/// T3.7 (judgment-log 142, K3; Q8, J-10642): a glass decoration's card shows its tint and no
/// blur on the GPU. A window whose decoration is a tinted glass over a blurred backdrop
/// (`effects::glass_tests::glass_decoration`) blurs in place on the desktop; its WINDOW card
/// at half size (shown, then minimized: the frame's own pieces, then pieces made where it
/// rests without an aero frame) shows the tint over the mode's background on its band: the
/// tint premultiplied over the background, `tint × a + background × (1 − a)` a channel in the
/// blend space, which SDR encodes as it is (within 2: F2b-a-8 of the m8 R2 review, an opaque
/// or an unpremultiplied tint is off by more), and while the card shows the output blurs no
/// glass (no run, reuse or kept blur).
#[test]
fn a_glass_decorations_card_shows_its_tint_and_no_blur_on_the_gpu() {
    let mut gpu = desk(
        "a_glass_decorations_card_shows_its_tint_and_no_blur_on_the_gpu",
        Scale120::ONE,
    );
    let mut client = gpu.fixture().connect().expect("a client");
    let glass = crate::app::effects::glass_tests::glass_decoration(
        (WINDOW.0 as u32, WINDOW.1 as u32),
        6.0,
        None,
        None,
    );
    let (toplevel, id) = map(&mut gpu, &mut client, Some(glass.clone()));
    assert!(gpu.present(), "the desktop");
    gpu.read_output();
    for _ in 0..2 {
        gpu.present();
        gpu.read_output();
    }
    let desktop = glass_counts(&mut gpu);
    assert!(desktop.0 > 0, "its glass blurs in place: {desktop:?}");
    let frame = frame_of(&mut gpu, id);
    let card = half_card(frame, Scale120::ONE);
    // The glass decoration's tint: `#30406080`, over the mode's opaque background.
    let tint = [0x30u8, 0x40, 0x60];
    let a = f64::from(0x80u8) / 255.0;
    let band = tint.map(|c| (f64::from(c) * a + f64::from(BACKGROUND) * (1.0 - a)).round() as u8);

    for minimized in [false, true] {
        if minimized {
            minimize(&mut gpu, &mut client, toplevel, id, glass.clone());
        }
        let what = if minimized { "minimized" } else { "shown" };
        let before = glass_counts(&mut gpu);
        let (_, image) = shown(&mut gpu, card_mode(card));
        for i in 1..=2 {
            gpu.present_at(after(MonotonicClock.now(), 20 * i));
            gpu.read_output();
        }
        assert_eq!(
            glass_counts(&mut gpu),
            before,
            "{what}: no glass blurred, reused or kept for its card"
        );
        let mid_x = card.left() + card.width() / 2.0;
        let p = px(&image, mid_x, card.top() + 4.0);
        assert!(
            (0..3).all(|c| p[c].abs_diff(band[c]) <= 2),
            "{what}: its band shows the tint over the background, {band:?}: {p:?}"
        );
        closed(&mut gpu);
    }

    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// The images the device leases as layers (thumbnails among them), once what nothing uses
/// went back to the pool, and those the pool keeps (returning or idle).
fn leased(gpu: &mut GpuFixture) -> (u64, usize) {
    gpu.settle();
    let census = gpu.env().census().snapshot();
    let stats = gpu.renderer().borrow().offscreen_stats();
    (census.count(IMAGE_LAYER), stats.returning + stats.idle)
}

/// T3.8 (judgment-log 142, K3): a decorated card's images go back to the pool with the last
/// mode. While the card shows, its decorated layer and its thumbnail are leased (two layer
/// images more than the desktop's); once the mode closed its thumbnail is let go, and once the
/// layers' maintenance ran twice without a scene asking for the layer (as a session's does),
/// no decorated layer is kept, the device leases as many layer images as before the mode and
/// both images are in the pool.
#[test]
fn decorated_cards_let_go_of_their_layers_with_the_last_mode_on_the_gpu() {
    let mut gpu = desk(
        "decorated_cards_let_go_of_their_layers_with_the_last_mode_on_the_gpu",
        Scale120::ONE,
    );
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id) = map(&mut gpu, &mut client, Some(red_framed()));
    assert!(gpu.present(), "the desktop");
    gpu.read_output();
    let window = (gpu.fixture().state().windows().get(id))
        .expect("the window")
        .window()
        .clone();
    let (layers, pooled) = leased(&mut gpu);
    let frame = frame_of(&mut gpu, id);

    let (_, image) = shown(&mut gpu, card_mode(half_card(frame, Scale120::ONE)));
    drop(image);
    assert_eq!(gpu.thumbnails_kept(), 1, "its card");
    assert!(gpu.holds_decorated_layer(&window), "its decorated layer");
    assert_eq!(
        leased(&mut gpu).0,
        layers + 2,
        "its decorated layer and its thumbnail leased"
    );
    closed(&mut gpu);
    gpu.forget_window_layers();
    assert!(
        !gpu.holds_decorated_layer(&window),
        "no decorated layer kept"
    );
    let (after_layers, after_pooled) = leased(&mut gpu);
    assert_eq!(
        after_layers, layers,
        "as many layer images as before the mode"
    );
    assert!(
        after_pooled >= pooled + 2,
        "both its images back in the pool: {after_pooled} from {pooled}"
    );

    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// W8-R3#5's wiring (its L0 is `thumbnails::tests::a_failed_turn_counts_every_image_it_lets_go`;
/// T3.8's shape): a card of a minimized window (one on the output has its client layer from the
/// frame's own windows, not from the card) whose decoration rounds its client's corners and
/// whose client has two surfaces leases its thumbnail's image, its decorated layer's and its
/// client layer's, in that order. With the pool's budget what it held before less a byte past
/// those three, the card's turn leases the first two and the pool refuses the third: the turn
/// lets go of both, which come back at the next maintenance, and that is no room the refusal
/// waits for. Of three maintenances (each after the GPU is waited for and the caches swept)
/// none asks the overview's output for a frame. Read the premises first: the full turn leased
/// three images, the refused one two and no client layer, and the first maintenance took two
/// back.
#[test]
fn a_rounded_cards_images_let_go_for_its_refused_client_layer_wake_no_frame_on_the_gpu() {
    use koke_ui::{Fill, Style};

    use crate::app::window_layers::bent::testing::framed_looking;

    let mut gpu = desk(
        "a_rounded_cards_images_let_go_for_its_refused_client_layer_wake_no_frame_on_the_gpu",
        Scale120::ONE,
    );
    let mut client = gpu.fixture().connect().expect("a client");
    let look = Style {
        fill: Some(Fill::Solid(Color(0xFF00_00FF))),
        corner_radius: Some(16.0),
        ..Style::default()
    };
    let rounded = framed_looking((WINDOW.0 as u32, WINDOW.1 as u32), look, None);
    let (toplevel, id) = map(&mut gpu, &mut client, Some(rounded.clone()));
    let sub = client
        .create_subsurface(toplevel, (8, 8))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(
            sub,
            ShmContents::White {
                width: 16,
                height: 16,
            },
        )
        .expect("its buffer");
    client.commit(toplevel).expect("the parent's commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "the desktop");
    gpu.read_output();
    minimize(&mut gpu, &mut client, toplevel, id, rounded);
    let output = gpu.fixture().output_id();
    let frame = frame_of(&mut gpu, id);
    let card = || card_mode(half_card(frame, Scale120::ONE));
    let renderer = gpu.renderer();
    let at_rest = |gpu: &mut GpuFixture| {
        gpu.forget_window_layers();
        gpu.settle();
        gpu.maintain_offscreen(MonotonicClock.now());
        gpu.renderer().borrow().offscreen_use().in_use
    };

    let before = at_rest(&mut gpu);
    let leases = renderer.borrow().offscreen_leases();
    let (scene, image) = shown(&mut gpu, card());
    drop(image);
    let full = renderer.borrow().offscreen_leases().wrapping_sub(leases);
    let drawn = renderer.borrow().offscreen_use().in_use;
    assert!(
        matches!(&pictures(&scene)[..], [Some(_)]),
        "drawn at the full budget"
    );
    drop(scene);
    assert_eq!(
        full, 3,
        "the premise: its thumbnail's image, its decorated layer and its client layer"
    );
    closed(&mut gpu);
    let rest = at_rest(&mut gpu);

    renderer
        .borrow_mut()
        .set_offscreen_budget(rest + (drawn - before) - 1);
    let leases = renderer.borrow().offscreen_leases();
    open(&mut gpu, card());
    let refused = gpu.present_prepared_at(after(MonotonicClock.now(), 20));
    gpu.release_host_buffers();
    assert!(
        matches!(&pictures(&refused)[..], [None]),
        "its client layer refused: no picture"
    );
    drop(refused);
    assert_eq!(
        renderer.borrow().offscreen_leases().wrapping_sub(leases),
        2,
        "the premise: its thumbnail's image and its decorated layer leased"
    );
    assert_eq!(gpu.window_layers(), 0, "the premise: and no client layer");
    assert!(
        !gpu.fixture().state().declared_draw_needs_frame(output),
        "the refused frame asks for no other"
    );
    let _ = gpu.fixture().state_mut().take_redraw();
    for round in 0..3 {
        let idle = renderer.borrow().offscreen_stats().idle;
        gpu.settle();
        gpu.maintain_offscreen(MonotonicClock.now());
        if round == 0 {
            let stats = renderer.borrow().offscreen_stats();
            assert_eq!(
                (stats.returning, stats.idle),
                (0, idle + 2),
                "the premise: the two images the turn let go came back alone"
            );
        }
        let asked = gpu.fixture().state_mut().take_redraw().animating;
        assert!(
            !asked.contains(&output),
            "maintenance {round}: no frame asked of the overview's output: {asked:?}"
        );
    }

    renderer
        .borrow_mut()
        .set_offscreen_budget(koke_render::Renderer::OFFSCREEN_BUDGET);
    drop(renderer);
    closed(&mut gpu);
    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// F2b-a-6 of the m8 R2 review (T3.8's shape; its L0 is
/// `thumbnails::tests::a_maintenance_while_no_mode_shows_lets_go_of_the_overviews_pictures`): a
/// card's images go back to the pool when the last output goes with its mode. While the card
/// shows, its decorated layer and its thumbnail are leased; the only output then goes without
/// a frame that closes the mode (none comes: no frame lets go of the thumbnails), and after two
/// of the runtime's maintenances (`app::runtime::sweep_pictures` and the pool's), no thumbnail
/// is kept, the device leases as many layer images as before the mode, and both images are in
/// the pool.
#[test]
fn a_cards_images_go_back_to_the_pool_when_the_last_output_goes_on_the_gpu() {
    let mut gpu = desk(
        "a_cards_images_go_back_to_the_pool_when_the_last_output_goes_on_the_gpu",
        Scale120::ONE,
    );
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id) = map(&mut gpu, &mut client, Some(red_framed()));
    assert!(gpu.present(), "the desktop");
    gpu.read_output();
    let (layers, pooled) = leased(&mut gpu);
    let frame = frame_of(&mut gpu, id);

    let (_, image) = shown(&mut gpu, card_mode(half_card(frame, Scale120::ONE)));
    drop(image);
    assert_eq!(gpu.thumbnails_kept(), 1, "its card");
    assert_eq!(
        leased(&mut gpu).0,
        layers + 2,
        "its decorated layer and its thumbnail leased"
    );
    // As a backend whose last head went (the fixture keeps an output of its own: the state
    // alone loses it).
    let output = gpu.fixture().output_id();
    assert!(
        gpu.fixture().state_mut().remove_output(output),
        "the state showed it"
    );
    assert!(
        !gpu.fixture().state().overview_modes_show(),
        "the mode went with its output"
    );
    let t = MonotonicClock.now();
    for ms in [1, 2] {
        gpu.settle();
        gpu.maintain_pictures(after(t, ms));
    }
    assert_eq!(gpu.thumbnails_kept(), 0, "no thumbnail kept");
    let (after_layers, after_pooled) = leased(&mut gpu);
    assert_eq!(
        after_layers, layers,
        "as many layer images as before the mode"
    );
    assert!(
        after_pooled >= pooled + 2,
        "both its images back in the pool: {after_pooled} from {pooled}"
    );

    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// The smallest local scale at which `map` draws `area`: the smaller singular value of its
/// Jacobian, the least of the area's four corners (K4''s measure).
fn smallest_scale_over(
    map: &Homography<OutputPhysical, OutputPhysical>,
    area: Rect<f64, OutputPhysical>,
) -> f64 {
    let corners = [
        (area.left(), area.top()),
        (area.right(), area.top()),
        (area.left(), area.bottom()),
        (area.right(), area.bottom()),
    ];
    (corners.into_iter())
        .map(|(x, y)| {
            let [[p, q], [r, s]] = map.jacobian(Point::new(x, y)).expect("a mapped corner");
            ((p + s).hypot(q - r) - (p - s).hypot(q + r)).abs() / 2.0
        })
        .fold(f64::INFINITY, f64::min)
}

/// The node of `scene`'s declared mode that draws the window's card.
fn the_card(scene: &SceneSnapshot) -> &crate::elements::declared::SceneNode {
    let declared = scene.declared.as_ref().expect("the declared mode");
    (declared.nodes.iter())
        .find(|node| matches!(node.content, NodeContent::Thumbnails { .. }))
        .expect("its card")
}

/// F2b-a-4's wiring (J-12045; W9's E3): K4' measures a decorated card over its clip, where its
/// band and borders are drawn from its layer too (`Thumbnails::resolve_asks` asks
/// `CardScales::at` for the card's picture), not over its window's rest. The red-framed white
/// window (its band 28 px) is drawn by a WINDOW card turned back, its top farther (x' = a·u / w,
/// y' = a·v / w with w = 1 − g·v, u and v from the middle of the window's geometry's bottom
/// edge, then moved onto a 640x400 output), so that its geometry is drawn at 0.6 and more and
/// its clip, whose top is the band's, below 0.5: over three frames the card never shows its
/// layer, and the third shows its thumbnail. Expected red with the rest in place of
/// `scales.at(look)` (not seen: no GPU run): its layer from the first frame whose turn draws
/// it. If the scales are not so, read the premise first: the clip is not the frame's box.
#[test]
fn a_decorated_card_turned_back_is_measured_over_its_band_on_the_gpu() {
    use crate::app::thumbnails::{LAYER_FROM, THUMBNAIL_BELOW};

    let mut gpu =
        GpuFixture::new("a_decorated_card_turned_back_is_measured_over_its_band_on_the_gpu");
    gpu.fixture().bypass_trial_markers();
    gpu.set_output(640, 400, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id) = map(&mut gpu, &mut client, Some(red_framed()));
    assert!(gpu.present(), "the desktop");
    gpu.read_output();
    let frame = frame_of(&mut gpu, id);
    let rest = rect(
        frame.left() + f64::from(INSETS.left),
        frame.top() + f64::from(INSETS.top),
        f64::from(WINDOW.0),
        f64::from(WINDOW.1),
    );
    // The card's clip, which its node's unit square is put on (the frame where its picture
    // shows it).
    let (scene, _) = shown(&mut gpu, card_mode(half_card(frame, Scale120::ONE)));
    let clip = the_card(&scene).clip;
    drop(scene);
    closed(&mut gpu);

    let (a, g) = (2.1, 0.015);
    type Map = Homography<OutputPhysical, OutputPhysical>;
    let from_bottom = Map::from_rows([
        [1.0, 0.0, -(rest.left() + rest.width() / 2.0)],
        [0.0, 1.0, -rest.bottom()],
        [0.0, 0.0, 1.0],
    ]);
    let turned_back = Map::from_rows([[a, 0.0, 0.0], [0.0, a, 0.0], [0.0, -g, 1.0]]);
    let onto_output = Map::from_rows([[1.0, 0.0, 320.0], [0.0, 1.0, 330.0], [0.0, 0.0, 1.0]]);
    let card = from_bottom.then(&turned_back).then(&onto_output);
    open(
        &mut gpu,
        mode(
            Source::OutputWindows,
            vec![template(View::Window, true, 0)],
            &[Look::once(unit_onto(clip).then(&card))],
        ),
    );
    let t = MonotonicClock.now();
    for n in 1..=3 {
        // Nothing of the still card changes after the first frame: no damage of its own.
        let scene = gpu.prepared_scene_at(after(t, 20 * n));
        assert!(gpu.present_scene_in_full(&scene), "frame {n}: drawn");
        gpu.release_host_buffers();
        if n == 1 {
            let node = the_card(&scene);
            let geometry = smallest_scale_over(&node.map, rest);
            let band = smallest_scale_over(&node.map, node.clip);
            assert!(
                geometry >= LAYER_FROM && band < THUMBNAIL_BELOW,
                "the premise: the geometry drawn at {geometry} (0.6 or more), the clip {:?} at \
                 {band} (below 0.5)",
                node.clip
            );
        }
        let shows = pictures(&scene);
        let layer = matches!(shows.as_slice(), [Some(NodePicture::Layer(_))]);
        assert!(!layer, "frame {n}: not its layer");
        if n == 3 {
            assert!(
                matches!(shows.as_slice(), [Some(NodePicture::Thumbnail(_))]),
                "frame {n}: its thumbnail: {:?}",
                (shows.iter())
                    .map(|p| p.as_ref().map(|p| p.thumbnail().is_some()))
                    .collect::<Vec<_>>()
            );
        }
    }
    close(&mut gpu);
    assert!(gpu.present_at(after(t, 100)), "a frame");
    gpu.read_output();

    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// DP-2's mode and scale (the user's 4K output at 1.5).
const DP2: (i32, i32) = (3840, 2160);
const DP2_SCALE: u32 = 180;
/// A frame's time at 144 Hz.
const FRAME: Duration = Duration::from_micros(6944);

/// One submission measured: its passes' times, and the CPU the frame's preparation took (the
/// scene, the decorations' and the cards' pieces, the layers, the thumbnails' revisions and
/// turns; a debug build's).
struct Measured {
    times: PassTimes,
    prepared: Duration,
}

/// The measures of one phase of a run.
#[derive(Default)]
struct Phase {
    frames: Vec<Measured>,
}

impl Phase {
    fn kind(&self, kind: PassKind) -> Vec<Duration> {
        (self.frames.iter())
            .filter_map(|m| kind.time(&m.times))
            .collect()
    }

    /// `kind`'s times told: how many submissions recorded it, their median and largest, and
    /// how many overran twice its budget (what the budget's window counts).
    fn told(&self, kind: PassKind) -> String {
        let times = self.kind(kind);
        let over = times.iter().filter(|t| **t > kind.budget() * 2).count();
        format!(
            "{} {} of {}: median {:?}, max {:?}, over 2x its budget ({:?}) {over}",
            kind.name(),
            times.len(),
            self.frames.len(),
            median(times.clone()),
            times.iter().max().copied().unwrap_or_default(),
            kind.budget() * 2,
        )
    }

    fn prepared(&self) -> String {
        let cpu: Vec<Duration> = self.frames.iter().map(|m| m.prepared).collect();
        format!(
            "preparation CPU (debug build): median {:?}, max {:?}",
            median(cpu.clone()),
            cpu.iter().max().copied().unwrap_or_default()
        )
    }
}

fn median(mut times: Vec<Duration>) -> Duration {
    if times.is_empty() {
        return Duration::ZERO;
    }
    times.sort();
    times[times.len() / 2]
}

/// The whole of one submission's passes.
fn total(times: &PassTimes) -> Duration {
    times.upload
        + times.scene
        + times.backdrop
        + times.encode
        + times.capture
        + [
            times.snapshot,
            times.layer,
            times.mip_gen,
            times.post,
            times.tone_map,
            times.blur,
            times.user,
        ]
        .into_iter()
        .flatten()
        .sum::<Duration>()
}

/// A measure's run: the frames drawn in full for their targets, each fed to a budget monitor
/// of Layer and MipGen at its time on the run's own line (144 Hz while something moves).
struct Run {
    monitor: BudgetMonitor<&'static str>,
    effects: PassEffects<&'static str>,
    trips: Vec<String>,
    line: MonoTime,
    /// How many of the last frame's node windows had no picture (K4''s cards draw their
    /// windows' layers, not thumbnails: judgment-log 142.6).
    unpictured: usize,
}

impl Run {
    fn new() -> Self {
        static KINDS: [PassKind; 2] = [PassKind::Layer, PassKind::MipGen];
        Self {
            monitor: BudgetMonitor::watching(&KINDS),
            effects: PassEffects::default()
                .with(PassKind::Layer, "cards")
                .with(PassKind::MipGen, "cards"),
            trips: Vec::new(),
            line: MonoTime::ORIGIN,
            unpictured: 0,
        }
    }

    /// Draws the frame for `target` in full after a loop's work before its frames (the
    /// decorations run, a focus change's transition among them, and their texts going up),
    /// `step` after the last on the run's line, into `phase`.
    fn frame(&mut self, gpu: &mut GpuFixture, target: MonoTime, step: Duration, phase: &mut Phase) {
        gpu.fixture().settle(&mut []).expect("settled");
        let renderer = gpu.renderer();
        let _ran = gpu
            .fixture()
            .state_mut()
            .run_ui_paint(&mut *renderer.borrow_mut());
        let before = ThreadCpu.taken();
        let scene = gpu.prepared_scene_at(target);
        let prepared = ThreadCpu.taken().saturating_sub(before);
        self.unpictured = pictures(&scene).iter().filter(|p| p.is_none()).count();
        let times = gpu.present_measured(&scene);
        drop(scene);
        assert!(
            total(&times) < Duration::from_millis(200),
            "one submission stays under 200 ms: {times:?}"
        );
        self.line = self.line.checked_add(step).expect("a time");
        let trips = self.monitor.submitted(Submission {
            output: gpu.fixture().output_id(),
            at: self.line,
            times: FrameTimes::Measured(times),
            effects: &self.effects,
        });
        self.trips.extend(trips.iter().map(|t| format!("{t:?}")));
        phase.frames.push(Measured { times, prepared });
    }
}

/// The session's idle maintenance (`Runtime::maintain`, once a second): the GPU waited for,
/// the renderer's caches swept, and the offscreen images given back whose last use completed
/// idle again for reuse (the pool's maintenance; without it they stay counted as returning).
fn maintenance(gpu: &mut GpuFixture) {
    gpu.settle();
    (gpu.renderer().borrow_mut())
        .maintain_offscreen(MonotonicClock.now())
        .expect("the pool maintained");
}

/// Who decorates a measure's windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dress {
    /// kokeWM, by its own tree (the default package's: the measure sets it): the cards are
    /// copied from decorated layers.
    Own,
    /// The clients: the cards are copied from raw layers, as before K3 (the baseline).
    Client,
}

/// Maps `n` white windows of `client` of `size` (logical) titled "Window i", decorated as
/// `dress` says, their frames placed by `place(i)`; their toplevels and ids.
fn titled_windows(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    dress: Dress,
    n: usize,
    (width, height): (i32, i32),
    place: impl Fn(usize) -> (f64, f64),
) -> Vec<(ClientToplevel, WindowId)> {
    let mode = match dress {
        Dress::Own => DecorationMode::Server,
        Dress::Client => DecorationMode::Client,
    };
    (0..n)
        .map(|i| {
            let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
            client.decorate(toplevel, Some(mode)).expect("a decoration");
            client
                .set_title(toplevel, &format!("Window {i}: a decorated card's title"))
                .expect("a title");
            client.commit(toplevel).expect("the initial commit");
            gpu.fixture().roundtrip(client).expect("a roundtrip");
            client
                .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
                .expect("mapped");
            gpu.fixture().roundtrip(client).expect("a roundtrip");
            let state = gpu.fixture().state_mut();
            let id = state.windows().focus().expect("the new window");
            let size = state.windows().rect(id).expect("its frame").size();
            let (x, y) = place(i);
            let frame = Rect::new(koke_geom::Point::new(x, y), size).expect("a frame");
            state.apply_effect(Effect::Wm(WmOp::Place(id, frame)));
            (toplevel, id)
        })
        .collect()
}

/// kokeWM's own decoration for every window: the default package's tree (its frame, title,
/// buttons, a shadow of radius 60, its 100 ms focus transition).
fn own_decoration(gpu: &mut GpuFixture) {
    let tree = std::sync::Arc::new(
        crate::app::ui::convert::tree(&crate::app::ui::emergency::tests::default_package())
            .expect("a tree"),
    );
    gpu.fixture().state_mut().set_own_decoration(Some(tree));
}

/// The fixture of a measure on DP-2's mode and scale, on a device without validation, its
/// windows decorated as `dress` says.
fn dp2(test: &str, dress: Dress) -> GpuFixture {
    let mut gpu = GpuFixture::for_timing(&format!("{test}_{dress:?}"));
    gpu.fixture().bypass_trial_markers();
    gpu
}

/// The text cache's holders, shapes, CPU rasters and GPU rasters (in use, unreferenced) now.
fn texts(gpu: &mut GpuFixture) -> String {
    format!("{:?}", gpu.fixture().state().ui_paint.texts().usage())
}

/// Asserts the measure's coarse bounds: `kind`'s median in `phase` within ten times its
/// budget.
fn within_tenfold(phase: &Phase, kind: PassKind, what: &str) {
    let times = phase.kind(kind);
    assert!(!times.is_empty(), "{what}: {} measured", kind.name());
    assert!(
        median(times.clone()) < kind.budget() * 10,
        "{what}: {}: a tenfold overrun: {times:?}",
        kind.name()
    );
}

/// Destroys `windows` of `client` and tears the fixture down.
fn finish(mut gpu: GpuFixture, mut client: TestClient, windows: Vec<(ClientToplevel, WindowId)>) {
    for (toplevel, _) in windows {
        client.destroy_toplevel(toplevel).expect("destroyed");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// The mode of the user's shape (their Flip-3D switcher's, judgment-log 142.1's D11: one card
/// a window, and a veil over the windows of the workspace shown): a WINDOW node for each of
/// the output's windows, about half its size, stepped down and right by index, and a GROUP
/// node of no item over the whole output (the workspace shown, its panels) dimmed to 0.55.
fn flip_shaped() -> Rc<DeclaredMode> {
    let (w, h) = (f64::from(DP2.0), f64::from(DP2.1));
    let card = |i: f64| unit_onto(rect(300.0 + 160.0 * i, 200.0 + 90.0 * i, 1250.0, 720.0));
    mode(
        Source::OutputWindows,
        vec![
            template(View::Window, true, 0),
            Template {
                panels: true,
                ..template(View::Group, false, 1)
            },
        ],
        &[
            Look::each(vec![card(0.0), card(1.0)]).at(vec![0, 1]),
            Look::once(unit_onto(rect(0.0, 0.0, w, h))).tint(0.55, 1.0),
        ],
    )
}

/// The measure of review finding 8, D11 and D17 (judgment-log 142.1: J-10683, J-10723,
/// J-10729), recorded (J-6105), not a gate (ignored: J-10790): decorated cards on DP-2's
/// 3840x2160 at 1.5, the user's shape ([`flip_shaped`]: 10 cards, a veil over the 6 windows
/// of the workspace shown; 2 windows on another workspace, 2 minimized), 1600x900 windows in
/// the default package's frame (a shadow of radius 60, titles), over six opens 800 ms apart
/// (the layers let go of before every other one, as a session's maintenance does after a
/// pause; the pool's maintenance before each, as the session's once a second): the frames
/// that draw the cards, steady frames, and at the choice a focus change (the default
/// package's 100 ms transition: the old and new focus's cards drawn again at its frames)
/// before the close. Each
/// submission's Layer and MipGen go to a budget monitor of the app's rule (`effects::budget`:
/// half of a 2 s window of at least 24 over twice the budget trips) on the run's own time
/// line; printed with the frame's preparation CPU (a debug build's: an upper bound) and the
/// text cache's state, and written to the test's artifact directory. The same with the
/// clients decorating the windows (raw cards, as before K3) is the baseline. A tenfold overrun
/// of a median fails, and so does a submission of 200 ms or more.
#[test]
#[ignore = "K3's DP-2 measure (judgment-log 142.6): run alone, on purpose, under the GPU rules"]
fn decorated_cards_on_dp2_against_the_layer_and_mip_budgets() {
    let mut record = String::new();
    for dress in [Dress::Own, Dress::Client] {
        record.push_str(&user_shape_on_dp2(dress));
    }
    eprintln!("{record}");
}

/// One run of [`decorated_cards_on_dp2_against_the_layer_and_mip_budgets`] with its windows
/// decorated as `dress` says: what it recorded.
fn user_shape_on_dp2(dress: Dress) -> String {
    let mut gpu = dp2(
        "decorated_cards_on_dp2_against_the_layer_and_mip_budgets",
        dress,
    );
    gpu.set_output(
        DP2.0,
        DP2.1,
        Scale120::from_wire(DP2_SCALE).expect("a scale"),
    );
    if dress == Dress::Own {
        own_decoration(&mut gpu);
    }
    let mut client = gpu.fixture().connect().expect("a client");
    let windows = titled_windows(&mut gpu, &mut client, dress, 10, (1600, 900), |i| {
        (40.0 + 70.0 * i as f64, 40.0 + 40.0 * i as f64)
    });
    let ids: Vec<WindowId> = windows.iter().map(|&(_, id)| id).collect();
    let groups: Vec<(WindowId, u32)> = (ids.iter().enumerate())
        .map(|(i, &id)| (id, if (6..8).contains(&i) { 2 } else { 1 }))
        .collect();
    grouped(&mut gpu, 2, 2, &groups);
    for &(toplevel, _) in &windows[8..] {
        client.set_minimized(toplevel).expect("a request");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let mut run = Run::new();
    let mut desktop = Phase::default();
    for _ in 0..3 {
        let now = MonotonicClock.now();
        run.frame(&mut gpu, after(now, 7), FRAME, &mut desktop);
    }
    let texts_before = texts(&mut gpu);

    let mode = flip_shaped();
    let (mut opening, mut steady, mut focus) =
        (Phase::default(), Phase::default(), Phase::default());
    let mut texts_open = String::new();
    let mut drawn_within = Vec::new();
    for cycle in 0..6 {
        if cycle % 2 == 0 {
            gpu.forget_window_layers();
        }
        // What the last close and the layers' forgetting gave back is idle again.
        maintenance(&mut gpu);
        open(&mut gpu, mode.clone());
        let start = MonotonicClock.now();
        let mut j = 0;
        while run.unpictured > 0 || j == 0 {
            j += 1;
            assert!(j <= 12, "{dress:?}: every card drawn within 12 frames");
            run.frame(&mut gpu, after(start, 7 * j), FRAME, &mut opening);
        }
        drawn_within.push(j);
        let mut at = Duration::from_millis(7 * j);
        while at < Duration::from_millis(450) {
            at += Duration::from_millis(50);
            let target = after(start, at.as_millis() as u64);
            run.frame(&mut gpu, target, Duration::from_millis(50), &mut steady);
        }
        // The choice: the focus goes to the next window (its card's frame fades in, the old
        // one's out, over the default package's 100 ms).
        let state = gpu.fixture().state_mut();
        let before = state.windows().focus();
        let next = ids[(cycle + 1) % 6];
        state.apply_effect(Effect::Wm(WmOp::Focus(Some(next))));
        state.tell_focus_change(before);
        let chosen = MonotonicClock.now();
        for f in 1..=18u32 {
            let target = chosen.checked_add(FRAME * f).expect("a time");
            run.frame(&mut gpu, target, FRAME, &mut focus);
        }
        let at = MonotonicClock.now();
        for s in 1..=6u64 {
            let target = after(at, 125 + 50 * s);
            run.frame(&mut gpu, target, Duration::from_millis(50), &mut steady);
        }
        if cycle == 0 {
            texts_open = texts(&mut gpu);
        }
        close(&mut gpu);
        let now = MonotonicClock.now();
        run.frame(
            &mut gpu,
            after(now, 7),
            Duration::from_millis(50),
            &mut steady,
        );
        assert_eq!(
            gpu.thumbnails_kept(),
            0,
            "{dress:?}: let go once the mode closed"
        );
    }
    let texts_after = texts(&mut gpu);

    let mut record = format!(
        "the user's shape on DP-2 (3840x2160 at 1.5), windows decorated: {dress:?}: 10 cards \
         (1600x900 windows{}), a veil over 6; six opens 800 ms apart, the layers let go of \
         before every other one, the pool maintained before each; drawn in full, without \
         validation\n",
        match dress {
            Dress::Own => ", the default package's frame",
            Dress::Client => " the clients decorate: raw cards, the baseline",
        }
    );
    for (name, phase) in [
        ("desktop", &desktop),
        ("opening (cards drawn)", &opening),
        ("steady", &steady),
        ("focus change at the choice", &focus),
    ] {
        record.push_str(&format!(
            "{name}: {}\n  {}\n  {}\n",
            phase.prepared(),
            phase.told(PassKind::Layer),
            phase.told(PassKind::MipGen)
        ));
    }
    record.push_str(&format!(
        "every card drawn within {drawn_within:?} frames of each open\n\
         budget monitor (Layer, MipGen; 2 s window, at least 24, half over 2x): trips {:?}\n\
         text cache before the opens {texts_before}\n  after the first open {texts_open}\n  \
         after the last close {texts_after}\n\n",
        run.trips
    ));
    let path = (gpu.env().artifact_dir()).join(format!("decorated-cards-dp2-{dress:?}.txt"));
    let _ = std::fs::write(&path, &record);
    within_tenfold(&opening, PassKind::Layer, "opening");
    within_tenfold(&opening, PassKind::MipGen, "opening");
    if dress == Dress::Own {
        within_tenfold(&focus, PassKind::Layer, "the focus change");
    }
    finish(gpu, client, windows);
    record
}

/// The same measure for the default package's expo (on the product path) over 40 decorated
/// 600x400 windows in 12 workspaces on DP-2 (D11's "the expo's 40": the pieces of the hidden
/// windows' cards made where they rest, their titles asked for at once, review finding 11),
/// opened three times by Super+E (the layers let go of and the pool maintained before each):
/// the frames until every tile's windows show from their thumbnails, then steady ones;
/// printed and written as above, and with the clients decorating the windows as the baseline.
#[test]
#[ignore = "K3's DP-2 measure (judgment-log 142.6): run alone, on purpose, under the GPU rules"]
fn the_expos_forty_decorated_cards_on_dp2_against_the_layer_and_mip_budgets() {
    let mut record = String::new();
    for dress in [Dress::Own, Dress::Client] {
        record.push_str(&expo_on_dp2(dress));
    }
    eprintln!("{record}");
}

/// One run of [`the_expos_forty_decorated_cards_on_dp2_against_the_layer_and_mip_budgets`]
/// with its windows decorated as `dress` says: what it recorded.
fn expo_on_dp2(dress: Dress) -> String {
    let mut gpu = dp2(
        "the_expos_forty_decorated_cards_on_dp2_against_the_layer_and_mip_budgets",
        dress,
    );
    crate::app::overview::product_tests::product(gpu.fixture());
    gpu.set_output(
        DP2.0,
        DP2.1,
        Scale120::from_wire(DP2_SCALE).expect("a scale"),
    );
    if dress == Dress::Own {
        own_decoration(&mut gpu);
    }
    let mut client = gpu.fixture().connect().expect("a client");
    let windows = titled_windows(&mut gpu, &mut client, dress, 40, (600, 400), |i| {
        let (col, row) = ((i % 5) as f64, ((i / 5) % 4) as f64);
        (100.0 + col * 440.0, 100.0 + row * 300.0)
    });
    let groups: Vec<(WindowId, u32)> = (windows.iter().enumerate())
        .map(|(i, &(_, id))| (id, (i % 12) as u32 + 1))
        .collect();
    grouped(&mut gpu, 12, 4, &groups);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let mut run = Run::new();
    let mut desktop = Phase::default();
    for _ in 0..3 {
        let now = MonotonicClock.now();
        run.frame(&mut gpu, after(now, 7), FRAME, &mut desktop);
    }
    let texts_before = texts(&mut gpu);
    let (mut opening, mut steady) = (Phase::default(), Phase::default());
    let mut drawn_within = Vec::new();
    for _ in 0..3 {
        gpu.forget_window_layers();
        // What the last close and the forgetting gave back is idle again.
        maintenance(&mut gpu);
        let start = MonotonicClock.now();
        gpu.fixture().key_combo(&[KEY_LEFTMETA, KEY_E]);
        let mut j = 0;
        while gpu.thumbnails_kept() < windows.len() || j == 0 {
            j += 1;
            assert!(
                j <= 40,
                "{dress:?}: every tile's windows drawn within 40 frames"
            );
            run.frame(&mut gpu, after(start, 7 * j), FRAME, &mut opening);
        }
        drawn_within.push(j);
        for s in 1..=6u64 {
            let target = after(start, 7 * j + 50 * s);
            run.frame(&mut gpu, target, Duration::from_millis(50), &mut steady);
        }
        gpu.fixture().key_combo(&[KEY_ESC]);
        let closed_at = MonotonicClock.now();
        let target = after(closed_at, 400);
        run.frame(&mut gpu, target, Duration::from_millis(400), &mut steady);
        assert_eq!(
            gpu.thumbnails_kept(),
            0,
            "{dress:?}: let go once the expo closed"
        );
    }
    let texts_after = texts(&mut gpu);
    let mut record = format!(
        "the default expo on DP-2 (3840x2160 at 1.5), windows decorated: {dress:?}: 40 600x400 \
         windows in 12 workspaces{}, three opens, the layers let go of and the pool maintained \
         before each; drawn in full, without validation\n",
        match dress {
            Dress::Own => " (the default package's frame)",
            Dress::Client => " (the clients decorate: raw tiles, the baseline)",
        }
    );
    for (name, phase) in [
        ("desktop", &desktop),
        ("opening (tiles drawn)", &opening),
        ("steady", &steady),
    ] {
        record.push_str(&format!(
            "{name}: {}\n  {}\n  {}\n",
            phase.prepared(),
            phase.told(PassKind::Layer),
            phase.told(PassKind::MipGen)
        ));
    }
    record.push_str(&format!(
        "every tile's windows drawn within {drawn_within:?} frames of each open\n\
         budget monitor (Layer, MipGen): trips {:?}\ntext cache before {texts_before}\n  after \
         {texts_after}\n\n",
        run.trips
    ));
    let path = (gpu.env().artifact_dir()).join(format!("expo-forty-dp2-{dress:?}.txt"));
    let _ = std::fs::write(&path, &record);
    within_tenfold(&opening, PassKind::Layer, "opening");
    within_tenfold(&opening, PassKind::MipGen, "opening");
    finish(gpu, client, windows);
    record
}
