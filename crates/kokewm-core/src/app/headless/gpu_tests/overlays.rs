// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's overlays in the headless mode on the real GPU (ADR-047), read back by an
//! independent device: one is on the screen where its anchor puts it, its bar moves to a new
//! length without a gap, a lost device draws it again, the cursor shows in front of it, no
//! capture shows it, and once it is gone the screen is what it was before.

use std::time::Duration;

use koke_geom::Point;
use koke_gpu::census_keys::DEVICES;
use koke_gpu::testing::GpuTestEnv;
use koke_policy::contract::ui::{
    UiAlign, UiAnimation, UiContent, UiDirection, UiFill, UiLength, UiNode, UiNodeId, UiSpring,
    UiStyle, UiText, UiVec2,
};
use koke_policy::contract::{
    Command, DeclareImage, Overlay, OverlayAnchor, OverlayId, Point as PolicyPoint, PolicyOutputId,
    ShowOverlay,
};
use koke_render::reference::Image8;

use super::Session;
use super::losses::{count, iterate_until};
use super::shares::{near, pixel_of};
use crate::app::census_keys::OSD_OVERLAYS;
use crate::app::cursor::declared::{CursorDeclaration, CursorForm, CursorId, CursorScope};
use crate::app::cursor::look::Look;
use crate::app::ipc::IpcTarget as _;
use crate::app::policy::images::ImageKey;
use crate::input::InputEvent;
use crate::output::render_state::InvalidateReason;
use crate::testkit::client::{CaptureFrameState, TestClient};
use crate::testkit::through_lut::{assert_through, strong};

/// The overlay's box, logical px, and its margin from the output's bottom.
const BOX: (u32, u32) = (160, 40);
const MARGIN: u32 = 20;
/// Its top-left corner on the first output (320x240 at scale 1), at the bottom's middle.
const CORNER: (u32, u32) = (80, 180);
/// Its label's width: the bar begins right of it.
const LABEL: u32 = 60;
const BACK: [u8; 4] = [32, 48, 64, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
/// Far longer than a test looks at an overlay it lets go of itself.
const LONG: Duration = Duration::from_secs(10);

fn colour([r, g, b, a]: [u8; 4]) -> Option<UiFill> {
    Some(UiFill::Solid(u32::from_be_bytes([r, g, b, a])))
}

fn px(value: u32) -> Option<UiLength> {
    Some(UiLength::Px(value as f32))
}

/// A box of `size` with `label`, white, and a green bar `level` long, whose length is on a
/// spring.
fn meter(size: (u32, u32), label: &str, level: u32) -> UiNode {
    let label = UiNode {
        content: UiContent::Text(UiText::Literal(label.into())),
        style: Some(UiStyle {
            width: px(LABEL),
            shrink: Some(0.0),
            color: Some(0xffff_ffff),
            font_size: Some(16.0),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(2))
    };
    let bar = UiNode {
        style: Some(UiStyle {
            width: px(level),
            height: px(8),
            fill: colour(GREEN),
            ..UiStyle::default()
        }),
        animation: Some(UiAnimation::Spring(UiSpring {
            response: 0.4,
            damping_fraction: 1.0,
        })),
        ..UiNode::new(UiNodeId(3))
    };
    UiNode {
        children: vec![label, bar],
        style: Some(UiStyle {
            width: px(size.0),
            height: px(size.1),
            direction: Some(UiDirection::Row),
            align_items: Some(UiAlign::Center),
            fill: colour(BACK),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    }
}

/// A policy of version 8 shows `tree` in place `id` of output `output` for `time`, or lets it
/// go; kokeWM refuses nothing of it.
fn show(s: &mut Session, id: u32, overlay: Option<(usize, UiNode, OverlayAnchor, Duration)>) {
    let overlay = overlay.map(|(output, tree, anchor, time)| Overlay {
        tree,
        output: Some(PolicyOutputId(s.app.heads[output].id.0)),
        anchor,
        margin: UiVec2 {
            x: 0.0,
            y: MARGIN as f32,
        },
        duration_ms: u32::try_from(time.as_millis()).expect("a short time"),
    });
    let shown = ShowOverlay {
        id: OverlayId(id),
        overlay,
    };
    (s.app.runtime.state_mut()).apply_commands(vec![Command::ShowOverlay(Box::new(shown))], 8);
}

fn volume(s: &mut Session, label: &str, level: u32, time: Duration) {
    let tree = meter(BOX, label, level);
    show(s, 1, Some((0, tree, OverlayAnchor::Bottom, time)));
}

/// How long the bar is on the first output, along its middle row.
fn bar(screen: &Image8) -> usize {
    (0..BOX.0)
        .filter(|x| near(screen.rgba(CORNER.0 + x, CORNER.1 + BOX.1 / 2), GREEN))
        .count()
}

/// Whether the first output shows the overlay's box, whole and opaque: its four corners are its
/// color, and what is around them is not.
fn boxed(screen: &Image8) -> bool {
    let (x, y) = CORNER;
    let (right, bottom) = (x + BOX.0 - 1, y + BOX.1 - 1);
    let within = [(x, y), (right, y), (x, bottom), (right, bottom)];
    let around = [
        (x - 1, y),
        (x, y - 1),
        (right + 1, bottom),
        (right, bottom + 1),
    ];
    within.iter().all(|&(x, y)| near(screen.rgba(x, y), BACK))
        && around.iter().all(|&(x, y)| !near(screen.rgba(x, y), BACK))
}

/// The pixels of the overlay's label.
fn label(screen: &Image8) -> Vec<[u8; 4]> {
    (CORNER.1..CORNER.1 + BOX.1)
        .flat_map(|y| (CORNER.0..CORNER.0 + LABEL).map(move |x| screen.rgba(x, y)))
        .collect()
}

/// Whether `label` has letters: pixels whose red is nearer the text's white than the box's.
fn lettered(label: &[[u8; 4]]) -> bool {
    label.iter().filter(|[r, ..]| *r > 150).count() > 20
}

fn colours(image: &Image8) -> Vec<[u8; 4]> {
    (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| image.rgba(x, y)))
        .collect()
}

/// The outputs settle, and are drawn no more while nothing changes. After an overlay's end, only
/// once it was let go of: its last frame shows it no more, and the outputs are drawn once again
/// as it goes.
fn rests(s: &mut Session, client: &mut TestClient, what: &str) {
    s.until(client, what, |s, _| s.settled());
    let quiet = s.app.stop.frames();
    for _ in 0..20 {
        s.iterate(Some(client));
    }
    assert_eq!(s.app.stop.frames(), quiet, "{what}: nothing is drawn");
}

/// An overlay is shown whole with its text, at rest asks for no frame, moves its bar to its next
/// level in place, and let go of leaves the screen as it was.
#[test]
fn an_overlay_is_shown_moves_in_place_and_leaves_nothing() {
    let env = GpuTestEnv::new("an_overlay_is_shown_moves_in_place_and_leaves_nothing");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let before = colours(&s.screen(0, &second));

    volume(&mut s, "42", 20, LONG);
    iterate_until(&mut s, &mut client, "it is shown whole", |s| {
        let screen = s.screen(0, &second);
        boxed(&screen) && bar(&screen) == 20 && lettered(&label(&screen))
    });
    rests(&mut s, &mut client, "it rests");
    let first = label(&s.screen(0, &second));

    volume(&mut s, "57", 90, LONG);
    let mut between = 0;
    iterate_until(&mut s, &mut client, "the bar reaches its level", |s| {
        let screen = s.screen(0, &second);
        assert!(boxed(&screen), "the box is whole meanwhile");
        assert!(lettered(&label(&screen)), "with a number");
        let long = bar(&screen);
        between += usize::from(long > 20 && long < 90);
        long == 90
    });
    assert!(between > 0, "the bar moves there");
    rests(&mut s, &mut client, "it rests again");
    assert_ne!(label(&s.screen(0, &second)), first, "another number");

    show(&mut s, 1, None);
    iterate_until(&mut s, &mut client, "it is gone", |s| {
        colours(&s.screen(0, &second)) == before && count(s, OSD_OVERLAYS) == 0
    });
    rests(&mut s, &mut client, "the desktop rests");
    assert_eq!(s.app.runtime.overlay_pictures(), 0);
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// An overlay goes by itself at the end of its time; on an output of scale 2 it is twice as many
/// pixels large, and the other output is not drawn for it.
#[test]
fn an_overlay_goes_by_itself_on_an_output_of_scale_2() {
    let env = GpuTestEnv::new("an_overlay_goes_by_itself_on_an_output_of_scale_2");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let before = [0, 1].map(|i| colours(&s.screen(i, &second)));

    let tree = UiNode {
        children: Vec::new(),
        ..meter((40, 20), "", 0)
    };
    let time = Duration::from_millis(400);
    show(&mut s, 2, Some((1, tree, OverlayAnchor::Top, time)));
    // 160x120 pixels: 80 of 160 wide, 40 of 120 high, its margin of 20 logical px above it.
    iterate_until(&mut s, &mut client, "it is shown whole", |s| {
        let screen = s.screen(1, &second);
        let back: Vec<(u32, u32)> = (0..screen.height)
            .flat_map(|y| (0..screen.width).map(move |x| (x, y)))
            .filter(|&(x, y)| near(screen.rgba(x, y), BACK))
            .collect();
        back.len() == 80 * 40 && back[0] == (40, 40) && back.last() == Some(&(119, 79))
    });
    assert_eq!(
        colours(&s.screen(0, &second)),
        before[0],
        "not on the other"
    );
    iterate_until(&mut s, &mut client, "it goes by itself", |s| {
        colours(&s.screen(1, &second)) == before[1] && count(s, OSD_OVERLAYS) == 0
    });
    rests(&mut s, &mut client, "the desktop rests");
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// A capture of the output shows the desktop without the overlay, which is on the screen
/// meanwhile.
#[test]
fn no_capture_shows_an_overlay() {
    let env = GpuTestEnv::new("no_capture_shows_an_overlay");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let before = colours(&s.screen(0, &second));

    volume(&mut s, "42", 20, LONG);
    iterate_until(&mut s, &mut client, "it is shown whole", |s| {
        boxed(&s.screen(0, &second))
    });
    let capture = (client.capture_output("HEADLESS-1", false)).expect("a capture");
    let (w, h) = (320, 240);
    let frame = client.capture_frame(capture, w, h).expect("a frame");
    s.until(&mut client, "the capture is answered", |_, c| {
        c.capture_frame_state(frame) != Some(CaptureFrameState::Pending)
    });
    let answered = client.capture_frame_state(frame);
    assert_eq!(answered, Some(CaptureFrameState::Ready));
    assert!(boxed(&s.screen(0, &second)), "on the screen meanwhile");
    let pixels = client.capture_frame_pixels(frame).expect("its pixels");
    let captured: Vec<[u8; 4]> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|at| {
            let [b, g, r, _] = pixel_of(&pixels, w, at);
            [r, g, b, 255]
        })
        .collect();
    let same = (captured.iter().zip(&before)).all(|(got, want)| near(*got, *want));
    assert!(same, "the capture is the desktop without it");
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// The place of the first output's pixels that a capture of it with the cursor shows as
/// `wanted`.
fn captured(s: &mut Session, client: &mut TestClient, wanted: [u8; 4]) -> Vec<(u32, u32)> {
    let (w, h) = (320, 240);
    let capture = (client.capture_output("HEADLESS-1", true)).expect("a capture");
    let frame = client.capture_frame(capture, w, h).expect("a frame");
    s.until(client, "the capture is answered", |_, c| {
        c.capture_frame_state(frame) != Some(CaptureFrameState::Pending)
    });
    let answered = client.capture_frame_state(frame);
    assert_eq!(answered, Some(CaptureFrameState::Ready));
    let pixels = client.capture_frame_pixels(frame).expect("its pixels");
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .filter(|&at| {
            let [b, g, r, _] = pixel_of(&pixels, w, at);
            near([r, g, b, 255], wanted)
        })
        .map(|(x, y)| (x as u32, y as u32))
        .collect()
}

/// The side of [`magenta_cursor`], and its color.
const SIDE: u32 = 16;
const MAGENTA: [u8; 4] = [255, 0, 255, 255];

/// The policy shows a magenta square instead of the plain cursor, the pointer in its corner.
fn magenta_cursor(s: &mut Session) {
    let state = s.app.runtime.state_mut();
    let rgba = MAGENTA.repeat((SIDE * SIDE) as usize);
    let key = ImageKey::of(SIDE, SIDE, 120, &rgba);
    state.restore_policy_images([DeclareImage {
        key: key.as_bytes().to_vec(),
        width: SIDE,
        height: SIDE,
        scale120: 120,
        rgba,
    }]);
    let cursor = CursorDeclaration {
        id: CursorId(1),
        look: Look::Image(key),
        hotspot: PolicyPoint { x: 0.0, y: 0.0 },
        scope: CursorScope::Everywhere,
        form: CursorForm::Replace,
        brightness: 1.0,
        live: None,
    };
    state.declare_policy_cursor(cursor).expect("declared");
}

/// The pointer goes to (`x`, `y`) on the first output.
fn point_at(s: &mut Session, (x, y): (u32, u32), time_us: u64) {
    let output = s.app.heads[0].id;
    crate::app::input::handle(
        s.app.runtime.state_mut(),
        InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(f64::from(x), f64::from(y)),
            time_us,
        },
    );
}

/// The policy's cursor shows whole in front of an overlay under it, at rest and while the
/// overlay moves, half on it and half off it; a capture with the cursor shows it and nothing of
/// the overlay.
#[test]
fn the_policys_cursor_shows_in_front_of_an_overlay() {
    let env = GpuTestEnv::new("the_policys_cursor_shows_in_front_of_an_overlay");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    magenta_cursor(&mut s);

    let magenta = |screen: &Image8| -> Vec<(u32, u32)> {
        (0..screen.height)
            .flat_map(|y| (0..screen.width).map(move |x| (x, y)))
            .filter(|&(x, y)| near(screen.rgba(x, y), MAGENTA))
            .collect()
    };
    // Over the bar, and across the box's upper edge.
    let places = [
        (CORNER.0 + LABEL + 4, CORNER.1 + BOX.1 / 2 - 8),
        (CORNER.0 + LABEL + 40, CORNER.1 - 8),
    ];
    for (step, (left, top)) in places.into_iter().enumerate() {
        point_at(&mut s, (left, top), step as u64 + 1);
        let whole: Vec<(u32, u32)> = (top..top + SIDE)
            .flat_map(|y| (left..left + SIDE).map(move |x| (x, y)))
            .collect();
        iterate_until(&mut s, &mut client, "the cursor shows", |s| {
            magenta(&s.screen(0, &second)) == whole
        });

        // The bar ends right of the cursor at both levels.
        volume(&mut s, "42", 80 - 60 * step as u32, LONG);
        let corner = (CORNER.0, CORNER.1 + BOX.1 - 1);
        let level = (CORNER.0 + LABEL + 72, CORNER.1 + BOX.1 / 2);
        iterate_until(&mut s, &mut client, "the overlay shows", |s| {
            let screen = s.screen(0, &second);
            let shows = near(screen.rgba(corner.0, corner.1), BACK);
            assert!(
                !shows || magenta(&screen) == whole,
                "whole over the overlay"
            );
            shows && near(screen.rgba(level.0, level.1), GREEN) == (step == 0)
        });
        rests(&mut s, &mut client, "it rests");
        assert_eq!(magenta(&s.screen(0, &second)), whole, "whole at rest");
        assert_eq!(
            captured(&mut s, &mut client, MAGENTA),
            whole,
            "captured whole"
        );
        let green = captured(&mut s, &mut client, GREEN);
        assert_eq!(green, [], "nothing of the overlay is captured");
        show(&mut s, 1, None);
    }
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// On an output with a correction (ADR-048) an overlay, its text and the policy's cursor half
/// over it and half beside it are what the LUT makes of them, once, as all else is; a capture
/// with the cursor has none of the LUT.
#[test]
fn an_overlay_and_the_cursor_over_it_go_through_the_outputs_lut_once() {
    let env = GpuTestEnv::new("an_overlay_and_the_cursor_over_it_go_through_the_outputs_lut_once");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    magenta_cursor(&mut s);
    let place = (CORNER.0 + LABEL + 40, CORNER.1 - 8);
    point_at(&mut s, place, 1);
    volume(&mut s, "42", 20, LONG);
    let bottom = (CORNER.0, CORNER.1 + BOX.1 - 1);
    iterate_until(&mut s, &mut client, "both are shown", |s| {
        let screen = s.screen(0, &second);
        near(screen.rgba(place.0, place.1), MAGENTA)
            && near(screen.rgba(place.0, place.1 + SIDE - 1), MAGENTA)
            && near(screen.rgba(bottom.0, bottom.1), BACK)
            && bar(&screen) == 20
            && lettered(&label(&screen))
    });
    rests(&mut s, &mut client, "they rest");
    let plain = s.screen(0, &second);

    let head = &mut s.app.heads[0];
    head.output.scene_mut().correct(Some(strong()));
    (head.output).invalidate_render_state(InvalidateReason::ColorChanged);
    let id = head.id;
    (s.app.runtime.state_mut()).redraw_scanout_of([id].into());
    iterate_until(&mut s, &mut client, "a corrected frame", |s| {
        colours(&s.screen(0, &second)) != colours(&plain)
    });
    rests(&mut s, &mut client, "it rests");
    let shown = s.screen(0, &second);
    assert_through(&strong(), &plain, &shown, 2, "the overlay and the cursor");

    let square: Vec<(u32, u32)> = (place.1..place.1 + SIDE)
        .flat_map(|y| (place.0..place.0 + SIDE).map(move |x| (x, y)))
        .collect();
    assert_eq!(captured(&mut s, &mut client, MAGENTA), square);
    show(&mut s, 1, None);
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// A lost device is rebuilt and the overlay is drawn again on the new one, its text too.
#[test]
fn an_overlay_is_drawn_again_after_a_lost_device() {
    let env = GpuTestEnv::new("an_overlay_is_drawn_again_after_a_lost_device");
    let second = env.second_device();
    let mut s = Session::start(&env, &["--debug-allow-gpu-lost"]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    volume(&mut s, "42", 20, LONG);
    iterate_until(&mut s, &mut client, "it is shown whole", |s| {
        let screen = s.screen(0, &second);
        boxed(&screen) && bar(&screen) == 20 && lettered(&label(&screen))
    });

    s.app.inject_gpu_lost();
    s.until(&mut client, "the device is rebuilt", |s, _| {
        s.app.recovery.rebuilds() == 1 || s.app.stop.is_stopping()
    });
    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    s.until(&mut client, "a frame of the new device flips", |s, _| {
        s.app.recovery.deadline().is_none()
    });
    iterate_until(&mut s, &mut client, "it is shown whole again", |s| {
        let screen = s.screen(0, &second);
        boxed(&screen) && bar(&screen) == 20 && lettered(&label(&screen))
    });
    assert_eq!(count(&mut s, DEVICES), 1);
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// An image an overlay at rest did not have comes with the rest of the new picture: until it is
/// up the overlay is as it was, and then it is there though nothing moves.
#[test]
fn an_overlay_at_rest_changes_whole_with_a_new_image() {
    let env = GpuTestEnv::new("an_overlay_at_rest_changes_whole_with_a_new_image");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let still = |level| {
        let mut tree = meter(BOX, "42", level);
        tree.children[1].animation = None;
        tree
    };
    let at_the_bottom = |tree| Some((0, tree, OverlayAnchor::Bottom, LONG));
    show(&mut s, 1, at_the_bottom(still(20)));
    iterate_until(&mut s, &mut client, "it is shown whole", |s| {
        let screen = s.screen(0, &second);
        boxed(&screen) && bar(&screen) == 20 && lettered(&label(&screen))
    });
    rests(&mut s, &mut client, "it rests");

    let red = [255, 0, 0, 255];
    let rgba = red.repeat(8 * 8);
    let key = ImageKey::of(8, 8, 120, &rgba).as_bytes().to_vec();
    let image = DeclareImage {
        key: key.clone(),
        width: 8,
        height: 8,
        scale120: 120,
        rgba,
    };
    let images = s.app.runtime.state_mut().policy.images_mut();
    images.declare(image).unwrap();
    let mut with_icon = still(60);
    with_icon.children.push(UiNode {
        content: UiContent::ImageKey(key),
        style: Some(UiStyle {
            width: px(8),
            height: px(8),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(4))
    });
    show(&mut s, 1, at_the_bottom(with_icon));
    iterate_until(&mut s, &mut client, "it changes", |s| {
        let screen = s.screen(0, &second);
        let icon = (colours(&screen).iter())
            .filter(|&&got| near(got, red))
            .count();
        let shown = (bar(&screen), icon);
        assert!([(20, 0), (60, 64)].contains(&shown), "{shown:?}");
        shown == (60, 64)
    });
    drop(client);
    s.end();
    drop(second);
    env.finish();
}
