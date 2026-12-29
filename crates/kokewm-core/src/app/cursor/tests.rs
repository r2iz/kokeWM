// SPDX-License-Identifier: GPL-3.0-or-later
//! The pointer's cursor against the headless fixture (m2-plan A6, L2): the shapes and cursor
//! surfaces clients ask for, where they show and at what size, and the settings.

use std::ffi::OsString;
use std::fs;

use koke_geom::{OutputFrame, OutputPhysical, Point, Scale120, Size, Transform};
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::input::pointer::CursorIcon;

use super::settings;
use crate::config::{CONFIG_FILE, CursorConfig, ModContext};
use crate::cursor::arrow::arrow_cursor;
use crate::cursor::{CursorImages, CursorSettings, XcursorTheme};
use crate::elements::scene::{SceneCursor, SceneImage, SceneSurface};
use crate::input::InputEvent;
use crate::testkit::client::{CursorShape, PreferredScales, ShmContents, TestClient};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fixture::Fixture;

/// The cursors of the fake theme of these tests.
const NAMES: [&str; 4] = ["default", "text", "pointer", "move"];

/// A fixture (one 1280x800 output at scale 1) that draws the fake theme at size 24.
fn fixture() -> Fixture {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&NAMES)), 24);
    fixture
}

/// [`fixture`] with a client whose window is at the origin (64x48), the pointer on it at
/// `at`.
fn on_window(at: (f64, f64)) -> (Fixture, TestClient) {
    let mut fixture = fixture();
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture.pointer_at(at.0, at.1);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    (fixture, client)
}

/// The cursor drawn on the fixture's first output.
fn cursor(fixture: &mut Fixture) -> Option<SceneCursor> {
    let id = fixture.output_id();
    fixture.state_mut().scene_cursor(id)
}

/// The physical pixel of the first output where the drawn cursor's top-left corner lands.
fn corner(fixture: &mut Fixture, loc: Point<f64, koke_geom::GlobalLogical>) -> (i32, i32) {
    let id = fixture.output_id();
    let frame = fixture.state().output_frame(id).expect("the output");
    let at: Point<i32, OutputPhysical> = frame.snap(loc).expect("on the output");
    (at.x(), at.y())
}

/// The drawn cursor as an image: its pixels, and its top-left corner on the first output.
fn drawn_image(fixture: &mut Fixture) -> (SceneImage, (i32, i32)) {
    match cursor(fixture) {
        Some(SceneCursor::Image(image)) => {
            let at = corner(fixture, image.loc);
            (image, at)
        }
        other => panic!("an image cursor: {other:?}"),
    }
}

/// The drawn cursor as a client's surface: the surface, and its top-left corner on the
/// first output.
fn drawn_surface(fixture: &mut Fixture) -> (SceneSurface, (i32, i32)) {
    match cursor(fixture) {
        Some(SceneCursor::Surface(surface)) => {
            let at = corner(fixture, surface.loc);
            (surface, at)
        }
        other => panic!("a surface cursor: {other:?}"),
    }
}

/// Asserts that `image` is the fake theme's `name` at `px` pixels.
fn assert_theme_image(image: &SceneImage, name: &str, px: u32) {
    let expected = FakeCursorTheme::image(name, px);
    assert_eq!(image.size, expected.size, "{name} at {px}");
    assert_eq!(image.pixels, expected.pixels, "{name} at {px}");
}

fn frame(mode: (i32, i32), wire: u32) -> OutputFrame {
    OutputFrame::new(
        Point::new(0, 0),
        Size::new(mode.0, mode.1).expect("a valid size"),
        Scale120::from_wire(wire).expect("a valid scale"),
        Transform::Normal,
    )
    .expect("a valid frame")
}

fn env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
    let vars: Vec<(String, OsString)> = vars
        .iter()
        .map(|&(k, v)| (k.to_owned(), v.into()))
        .collect();
    move |key| vars.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
}

fn cursor_settings(theme: &str, size: u32) -> CursorSettings {
    CursorSettings {
        theme: theme.into(),
        size,
    }
}

/// `[cursor]` wins over kokeWM's `XCURSOR_THEME` and `XCURSOR_SIZE`, which win over
/// `default` and 24; a variable that cannot name a theme or a size is ignored.
#[test]
fn the_settings_are_the_configurations_then_the_environments() {
    let none = CursorConfig::default();
    assert_eq!(settings(&none, env(&[])), cursor_settings("default", 24));
    let adwaita_32 = env(&[("XCURSOR_THEME", "Adwaita"), ("XCURSOR_SIZE", "32")]);
    assert_eq!(settings(&none, &adwaita_32), cursor_settings("Adwaita", 32));
    let breeze_48 = CursorConfig {
        theme: Some("breeze_cursors".into()),
        size: Some(48),
        ..CursorConfig::default()
    };
    assert_eq!(
        settings(&breeze_48, &adwaita_32),
        cursor_settings("breeze_cursors", 48)
    );
    let size_only = CursorConfig {
        theme: None,
        size: Some(40),
        ..CursorConfig::default()
    };
    assert_eq!(
        settings(&size_only, &adwaita_32),
        cursor_settings("Adwaita", 40)
    );
    for (theme, size) in [
        ("", ""),
        ("../themes/x", "big"),
        ("/usr/share/icons/Adwaita", "0"),
        ("default", "1000"),
        ("default", "-24"),
    ] {
        assert_eq!(
            settings(
                &none,
                env(&[("XCURSOR_THEME", theme), ("XCURSOR_SIZE", size)])
            ),
            cursor_settings("default", 24),
            "{theme:?}, {size:?}"
        );
    }
}

/// Where no client is under the pointer, the default shape shows with its hotspot on the
/// pointer's pixel; before the pointer came, and on another output, nothing.
#[test]
fn without_a_client_under_it_the_pointer_shows_the_default_shape() {
    let mut fixture = fixture();
    assert!(cursor(&mut fixture).is_none(), "no pointer yet");

    fixture.pointer_at(500.5, 300.25);

    let (image, at) = drawn_image(&mut fixture);
    assert_theme_image(&image, "default", 24);
    // (501, 300) less the hotspot (6, 8).
    assert_eq!(at, (495, 292));
    let other = crate::input::OutputId(999);
    assert!(fixture.state_mut().scene_cursor(other).is_none());
}

/// Plan A6 (L2): a shape requested with cursor-shape-v1 shows the theme's image of it, at
/// round(24 × scale) pixels, its hotspot on the pointer's pixel; a request with another
/// serial than the pointer's enter's is ignored.
#[test]
fn a_shape_request_shows_that_shape_of_the_theme() {
    let (mut fixture, mut client) = on_window((10.0, 20.0));
    assert_eq!(client.global_version("wp_cursor_shape_manager_v1"), Some(2));

    client
        .set_cursor_shape(CursorShape::Text)
        .expect("a shape request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (image, at) = drawn_image(&mut fixture);
    assert_theme_image(&image, "text", 24);
    assert_eq!(at, (10 - 6, 20 - 8));

    let serial = client.pointer_enter_serial().expect("an enter");
    client
        .set_cursor_shape_with_serial(CursorShape::Pointer, serial.wrapping_add(1))
        .expect("a shape request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_theme_image(&image_of(&mut fixture), "text", 24);

    // At scale 1.5, 36 pixels: (15, 30) less (9, 12).
    fixture.change_output(frame((1920, 1200), 180));
    fixture.pointer_at(10.0, 20.0);
    let (image, at) = drawn_image(&mut fixture);
    assert_theme_image(&image, "text", 36);
    assert_eq!(at, (15 - 9, 30 - 12));
}

/// A client may ask for a pointer's shapes after the pointer went, which it has not heard of
/// yet: the object it gets does nothing (Smithay left it uninitialised, and its backend
/// panics on that: third_party/smithay/README.md, 25). `gone` takes the pointer from seat0.
fn a_shape_asked_of_a_pointer_that_went(gone: impl FnOnce(&mut Fixture)) {
    let (mut fixture, mut client) = on_window((10.0, 20.0));
    gone(&mut fixture);
    client
        .set_cursor_shape(CursorShape::Text)
        .expect("the first request for a shape device");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("still connected");
}

#[test]
fn a_shape_device_of_a_pointer_no_seat_has_any_more_is_inert() {
    a_shape_asked_of_a_pointer_that_went(|fixture| {
        // The State keeps its handle: the pointer lives, on no seat.
        fixture.state_mut().seat.seat.remove_pointer();
    });
}

#[test]
fn a_shape_device_of_a_pointer_that_is_gone_is_inert() {
    a_shape_asked_of_a_pointer_that_went(|fixture| {
        let seat = &mut fixture.state_mut().seat;
        seat.pointer = seat.seat.add_pointer();
    });
}

fn image_of(fixture: &mut Fixture) -> SceneImage {
    drawn_image(fixture).0
}

/// Plan A6 (L2): a client's cursor surface shows with its hotspot on the pointer's pixel,
/// the hotspot scaled with the output (at 1.5, (3, 5) is (5, 8): halves round away from
/// zero).
#[test]
fn a_cursor_surface_shows_with_its_hotspot_on_the_pointer() {
    let (mut fixture, mut client) = on_window((10.0, 20.0));
    client
        .set_cursor_surface((16, 16), (3, 5))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let (tree, at) = drawn_surface(&mut fixture);
    assert_eq!(at, (10 - 3, 20 - 5));
    let size = with_renderer_surface_state(&tree.surface, |s| s.buffer_size());
    assert_eq!(size.flatten(), Some((16, 16).into()), "the client's buffer");

    fixture.change_output(frame((1920, 1200), 180));
    fixture.pointer_at(10.3, 20.7);
    // The pointer's pixel is (15, 31).
    assert_eq!(drawn_surface(&mut fixture).1, (15 - 5, 31 - 8));
}

/// The offset a cursor surface commits (`attach`'s x and y, or `wl_surface.offset`) moves
/// its hotspot the other way, from commit to commit.
#[test]
fn the_offset_of_a_cursor_surface_moves_its_hotspot() {
    let (mut fixture, mut client) = on_window((10.0, 20.0));
    client
        .set_cursor_surface((16, 16), (3, 5))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    client.offset_cursor_surface(2, 1).expect("an offset");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(drawn_surface(&mut fixture).1, (10 - 1, 20 - 4));

    client.offset_cursor_surface(-1, 0).expect("an offset");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(drawn_surface(&mut fixture).1, (10 - 2, 20 - 4));
}

/// A hotspot no pixel can be drawn from (a client's `set_cursor` or offsets near the ends of
/// i32) draws no cursor: kokeWM does not overflow on it.
#[test]
fn a_hotspot_out_of_reach_draws_no_cursor() {
    let (mut fixture, mut client) = on_window((10.0, 20.0));
    client
        .set_cursor_surface((16, 16), (i32::MIN, 0))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(cursor(&mut fixture).is_none(), "set_cursor's hotspot");

    client
        .set_cursor_surface((16, 16), (0, 0))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .offset_cursor_surface(0, i32::MAX)
        .expect("an offset");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(cursor(&mut fixture).is_none(), "an offset's hotspot");
}

/// A cursor surface is told the scale of the output it is drawn on (m2-plan A13), and told
/// again when that changes.
#[test]
fn a_cursor_surface_is_told_the_scale_of_its_output() {
    let (mut fixture, mut client) = on_window((10.0, 20.0));
    fixture.change_output(frame((1920, 1200), 180));
    client
        .set_cursor_surface((16, 16), (3, 5))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    drawn_surface(&mut fixture);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.cursor_preferred_scales().expect("a cursor surface"),
        PreferredScales {
            buffer_scale: Some(2),
            ..PreferredScales::default()
        }
    );

    fixture.change_output(frame((1280, 800), 120));
    drawn_surface(&mut fixture);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client
            .cursor_preferred_scales()
            .expect("a cursor surface")
            .buffer_scale,
        Some(1)
    );
}

/// A hidden cursor shows nothing; a cursor surface that is gone, the default shape; and the
/// pointer away from the client, the default shape, also once it is back until the client
/// asks again (as clients do at each enter).
#[test]
fn hidden_gone_and_left_cursors() {
    let (mut fixture, mut client) = on_window((10.0, 20.0));
    client.hide_cursor().expect("hidden");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(cursor(&mut fixture).is_none(), "hidden");

    client
        .set_cursor_surface((16, 16), (3, 5))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    drawn_surface(&mut fixture);
    client.destroy_cursor_surface().expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_theme_image(&image_of(&mut fixture), "default", 24);

    client.hide_cursor().expect("hidden");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_at(500.0, 500.0);
    assert_theme_image(&image_of(&mut fixture), "default", 24);
    fixture.pointer_at(10.0, 20.0);
    assert_theme_image(&image_of(&mut fixture), "default", 24);
}

/// The cursor is drawn while the pointer is on an output: it goes when the pointer leaves
/// them (the nested host's pointer left the window), and every move is drawn again.
#[test]
fn the_cursor_shows_while_the_pointer_is_on_an_output() {
    let mut fixture = fixture();
    fixture.pointer_at(100.0, 100.0);
    assert!(cursor(&mut fixture).is_some());

    fixture.state_mut().take_redraw();
    fixture.inject(InputEvent::PointerLeft);
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .iteration_damage()
            .is_some(),
        "drawn without it"
    );
    assert!(cursor(&mut fixture).is_none());

    fixture.pointer_at(101.0, 100.0);
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .iteration_damage()
            .is_some(),
        "drawn where it went"
    );
    assert!(cursor(&mut fixture).is_some());
    fixture.pointer_at(102.0, 100.0);
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .iteration_damage()
            .is_some(),
        "drawn where it went"
    );
}

/// The cursor surface's frame callbacks are answered with the windows'.
#[test]
fn the_cursor_surface_gets_its_frame_callbacks() {
    let (mut fixture, mut client) = on_window((10.0, 20.0));
    client
        .set_cursor_surface((16, 16), (3, 5))
        .expect("a cursor surface");
    client.request_cursor_frame().expect("a frame request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = fixture.output_id();
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .frame_callbacks
            .contains(&id)
    );

    let now = koke_time::Clock::now(&crate::app::clock::MonotonicClock);
    fixture.state_mut().send_frame_callbacks(id, now, None);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.cursor_frames_done(), 1);
}

/// The compositor's own shape wins over the client's while it is set, until the pointer's
/// next event decides it again: the move's or resize's, or the decoration's under the
/// pointer (none elsewhere; `app::decoration` tests those).
#[test]
fn the_compositors_shape_wins_while_it_is_set() {
    let (mut fixture, mut client) = on_window((10.0, 20.0));
    client
        .set_cursor_shape(CursorShape::Text)
        .expect("a shape request");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.state_mut().override_cursor(Some(CursorIcon::Move));
    assert_theme_image(&image_of(&mut fixture), "move", 24);
    fixture.state_mut().override_cursor(None);
    assert_theme_image(&image_of(&mut fixture), "text", 24);

    fixture.state_mut().override_cursor(Some(CursorIcon::Move));
    assert_theme_image(&image_of(&mut fixture), "move", 24);
    fixture.pointer_at(500.0, 500.0);
    assert_theme_image(&image_of(&mut fixture), "default", 24);
}

/// A started or reloaded `[cursor]` takes effect: the theme it names (one that is not
/// installed: the installed `default` theme's cursors, else the built-in arrow) at its size.
#[test]
fn the_cursor_follows_the_configuration() {
    let mut fixture = fixture();
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(
        dir.path().join(CONFIG_FILE),
        "[cursor]\ntheme = \"kokewm-no-such-theme\"\nsize = 32\n",
    )
    .expect("written");
    fixture
        .state_mut()
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    assert_eq!(
        fixture.state().cursor_settings(),
        &cursor_settings("kokewm-no-such-theme", 32)
    );

    fixture.pointer_at(100.0, 100.0);

    let (image, at) = drawn_image(&mut fixture);
    let installed = XcursorTheme::load("default").load("default", 32);
    match installed {
        Some(theirs) => {
            assert_eq!(image.pixels, theirs.pixels, "the installed default theme's");
            let hotspot = (theirs.hotspot.x(), theirs.hotspot.y());
            assert_eq!(at, (100 - hotspot.0, 100 - hotspot.1));
        }
        None => {
            assert_eq!(image.size, Size::new(32, 32).expect("a size"));
            assert_eq!(image.pixels, arrow_cursor(32).pixels);
            // The arrow's tip is 1.33 pixels in: 1.
            assert_eq!(at, (99, 99));
        }
    }
}

/// The wl_output names of the outputs of `Fixture::two_outputs`: the left one at 1.5 and
/// the right one at 1 (from x = 1280).
const LEFT: &str = "fixture-1";
const RIGHT: &str = "fixture-2";

/// `Fixture::two_outputs` drawing the fake theme at size 24.
fn two_outputs() -> Fixture {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    fixture
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&NAMES)), 24);
    fixture
}

/// [`two_outputs`] with a client whose window (1400x48 at the origin) reaches from the left
/// output into the right one, the pointer on it at `at`.
fn on_wide_window(at: (f64, f64)) -> (Fixture, TestClient) {
    let mut fixture = two_outputs();
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel_with(
            &mut client,
            ShmContents::SizedPattern {
                width: 1400,
                height: 48,
            },
            |_, _| Ok(()),
        )
        .expect("a mapped toplevel");
    fixture.pointer_at(at.0, at.1);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    (fixture, client)
}

/// Draws every output's scene, as a frame of each does, and lets `client` see what follows.
fn draw_every_output(fixture: &mut Fixture, client: &mut TestClient) {
    for id in fixture.output_ids() {
        let _scene = fixture.state_mut().scene_for(id);
    }
    fixture.roundtrip(client).expect("a roundtrip");
}

/// m2-plan B3 (L2): a cursor surface is on the outputs it touches, told the largest of their
/// scales, and leaves an output it no longer touches (CP-M2-1's N4).
#[test]
fn a_cursor_surface_is_on_the_outputs_it_touches_at_the_largest_scale() {
    let (mut fixture, mut client) = on_wide_window((1284.0, 20.0));
    client
        .set_cursor_surface((16, 16), (8, 8))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    draw_every_output(&mut fixture, &mut client);
    let names = |client: &TestClient| client.cursor_output_names().expect("a cursor surface");
    let buffer_scale = |client: &TestClient| {
        client
            .cursor_preferred_scales()
            .expect("a cursor surface")
            .buffer_scale
    };
    assert_eq!(names(&client), [LEFT, RIGHT], "from x = 1276 to 1292");
    assert_eq!(
        buffer_scale(&client),
        Some(2),
        "1.5, the larger, rounded up"
    );

    fixture.pointer_at(1300.0, 20.0);
    draw_every_output(&mut fixture, &mut client);
    assert_eq!(names(&client), [RIGHT], "from x = 1292");
    assert_eq!(buffer_scale(&client), Some(1));

    fixture.pointer_at(100.0, 20.0);
    draw_every_output(&mut fixture, &mut client);
    assert_eq!(names(&client), [LEFT]);
    assert_eq!(buffer_scale(&client), Some(2));
}

/// m2-plan B3: the cursor is drawn on every output it touches, not only on the one the
/// pointer is on. The default shape's hotspot is a quarter and a third into it.
#[test]
fn the_cursor_is_drawn_on_every_output_it_touches() {
    let mut fixture = two_outputs();
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };

    fixture.pointer_at(1281.0, 100.0);
    assert!(
        fixture.state_mut().scene_cursor(left).is_some(),
        "36 pixels at 1.5 from the left output's pixel 1922 - 9: back over its edge at 1920"
    );
    assert!(fixture.state_mut().scene_cursor(right).is_some());

    fixture.pointer_at(1300.0, 100.0);
    assert!(
        fixture.state_mut().scene_cursor(left).is_none(),
        "from the left output's pixel 1950 - 9"
    );
    assert!(fixture.state_mut().scene_cursor(right).is_some());
}

/// A cursor surface is on every output that has a pixel of it: its hotspot and the pointer are
/// rounded each by itself to the output's pixels, and the last ones can lie past the output's
/// logical size.
#[test]
fn a_cursor_surface_shows_down_to_its_last_pixel() {
    let on = |scale: u32, mode: (i32, i32), pointer: f64, hotspot: i32, side: i32| {
        let (mut fixture, mut client) = on_wide_window((100.0, 20.0));
        let left = fixture.output_id();
        fixture.change_outputs(&[(left, frame(mode, scale))]);
        client
            .set_cursor_surface((side, side), (hotspot, 0))
            .expect("a cursor surface");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        fixture.pointer_at(pointer, 20.0);
        let drawn = cursor(&mut fixture).is_some();
        draw_every_output(&mut fixture, &mut client);
        let names = client.cursor_output_names().expect("a cursor surface");
        assert_eq!(
            names.iter().any(|name| name == LEFT),
            drawn,
            "{mode:?} at {scale}"
        );
        drawn
    };
    // 640 and a third wide: its last pixel, 1920, begins at 640.
    assert!(on(360, (1921, 1080), 639.0, -1, 16));
    // Pixel 2 less 24 is -22, and 15 are 23 pixels: up to the first one.
    assert!(on(180, (1920, 1200), 1.0, 16, 15));
    assert!(!on(180, (1920, 1200), 1.0, 17, 15), "a pixel less");
}

/// The same beside another output: from the pointer there, the cursor reaches back over the edge.
#[test]
fn a_cursor_surface_shows_on_the_last_pixel_beside_a_seam() {
    let (mut fixture, mut client) = on_wide_window((100.0, 20.0));
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let beside = OutputFrame::new(
        Point::new(1097, 0),
        Size::new(1280, 800).expect("a size"),
        Scale120::ONE,
        Transform::Normal,
    )
    .expect("a frame");
    fixture.change_outputs(&[(left, frame((1920, 1200), 210)), (right, beside)]);
    client
        .set_cursor_surface((16, 16), (2, 2))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    // Pixel 1923 less 4.
    fixture.pointer_at(1099.0, 20.0);
    assert_eq!(drawn_surface(&mut fixture).1, (1919, 35 - 4));
    draw_every_output(&mut fixture, &mut client);
    let names = client.cursor_output_names().expect("a cursor surface");
    assert_eq!(names, [LEFT, RIGHT]);
    fixture.pointer_at(1100.0, 20.0);
    assert!(cursor(&mut fixture).is_none());
}

/// How many cursor images the fixture's cursor keeps (the census).
fn kept_images(fixture: &Fixture) -> u64 {
    fixture
        .census()
        .iter()
        .find(|(key, _)| key.name() == "cursor.images")
        .map_or(0, |(_, tally)| tally.count)
}

/// m2-plan O2b (design 6.8): a scale change forgets the cursor images of the sizes no output
/// draws at any more at once, without waiting for a frame to draw the cursor.
#[test]
fn a_scale_change_forgets_the_cursor_images_no_output_draws_at() {
    let mut fixture = two_outputs();
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    fixture.pointer_at(100.0, 100.0);
    let _ = fixture.state_mut().scene_cursor(left);
    let _ = fixture.state_mut().scene_cursor(right);
    assert_eq!(
        kept_images(&fixture),
        2,
        "36 pixels on the left, 24 on the right"
    );

    fixture.change_outputs(&[(left, frame((1920, 1200), 240))]);

    assert_eq!(
        kept_images(&fixture),
        1,
        "the 24 pixels of the right output only"
    );
    let _ = fixture.state_mut().scene_cursor(left);
    assert_eq!(
        kept_images(&fixture),
        2,
        "and 48 once the left one draws it"
    );
}

/// Regression for M2: a short-lived `cursor_capture` at a non-output scale inserts that size into
/// the theme cache; even if no capture session remains active by the next `scene_cursor()` call,
/// `retain_cursor_sizes()` must not skip pruning the stale non-output size.
#[test]
fn cursor_capture_at_non_output_scale_is_pruned_on_next_scene_cursor() {
    let mut fixture = fixture();
    let id = fixture.output_id();
    fixture.pointer_at(100.0, 100.0);

    // Warm the scale-1 (24 px) theme image and populate `retain_cursor_sizes` cache.
    assert!(fixture.state_mut().scene_cursor(id).is_some());
    assert_eq!(kept_images(&fixture), 1);

    // Simulate a short-lived capture asking for scale 2.0 (48 px) that finishes before the next
    // output frame draws.
    let scale2 = Scale120::from_wire(240).expect("scale 2.0");
    assert!(fixture.state_mut().cursor_capture(scale2).is_some());
    assert_eq!(
        kept_images(&fixture),
        2,
        "capture inserted the 48 px theme image"
    );

    // Next output frame draws at scale 1.0 with no active capture sessions: 48 px must be pruned.
    assert!(fixture.state_mut().scene_cursor(id).is_some());
    assert_eq!(
        kept_images(&fixture),
        1,
        "non-output 48 px cursor image pruned on next scene_cursor"
    );
}
