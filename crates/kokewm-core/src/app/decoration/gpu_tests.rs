// SPDX-License-Identifier: GPL-3.0-or-later
//! L3: kokeWM's decorations on the GPU (m6-plan U6; feature `gpu-tests`, run through
//! `scripts/check-gpu.sh`): the emergency frame and the default package's tree (the copy's
//! default stage) around a white 200x60 window, at the scales 1, 1.25, 1.5, 1.75 and 2,
//! focused and not, read back by an independent device and compared with Wayfire's look
//! painted over black (m4-plan E7): the translucent frame (#222222AA focused, #333333DD not;
//! the shadow is black over black), the window white, black past the frame, the maximize
//! button's grey disc in the title row with a square's outline in it; and a long title cut
//! to the room the buttons leave (no glyph of it right of the minimize button, and some near
//! that room's end). Then the same window maximized at the five scales (C-12; J-5023): the
//! same insets (insets by window state only: the output less the frame's 3 and the title
//! bar's 25), the same look filling the output, the restore button's two squares in the grey
//! disc, the title cut to its new room. The look is judged by `super::look`.

use std::sync::Arc;
use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_render::reference::Image8;
use koke_time::{Clock as _, MonoTime};

use super::look::{Framed, SIDE, TOP, title_fills_its_room, wayfire_look};
use crate::app::policy::bridge::Effect;
use crate::app::ui::emergency::tests::default_package;
use crate::testkit::client::{ClientToplevel, DecorationMode, ShmContents, TestClient};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::wm::WindowId;
use crate::wm::ops::{WindowMode, WmOp};

/// The window's size and where its frame is placed (logical px).
const SIZE: (i32, i32) = (200, 60);
const AT: (f64, f64) = (10.0, 10.0);

/// The output's mode (physical px) at every scale.
const OUTPUT: (i32, i32) = (480, 240);

/// The white window of [`SIZE`], its frame at [`AT`].
const PLACED: Framed = Framed {
    at: AT,
    client: (SIZE.0 as f64, SIZE.1 as f64),
};

/// A white SSD window titled `title`, its frame at [`AT`].
fn map(gpu: &mut GpuFixture, client: &mut TestClient, title: &str) -> (ClientToplevel, WindowId) {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.set_title(toplevel, title).expect("a title");
    client.commit(toplevel).expect("the initial commit");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: SIZE.0,
                height: SIZE.1,
            },
        )
        .expect("mapped");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let id = gpu.fixture().state().windows().focus().expect("the window");
    let placed = PLACED;
    let frame: Rect<f64, GlobalLogical> = Rect::new(
        Point::new(placed.at.0, placed.at.1),
        Size::new(placed.width(), placed.height()).expect("a size"),
    )
    .expect("a frame");
    gpu.fixture()
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, frame)));
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    // The cursor away from the frame at every scale (the output is 240x120 logical at 2);
    // over the maximized window's client area, away from what the checks read.
    gpu.fixture().pointer_at(230.0, 110.0);
    gpu.fixture().settle(&mut [client]).expect("settled");
    (toplevel, id)
}

/// The frame drawn once its texts are up (`ready` says when the read-back has what it
/// waits for; the last one read after 10 s, for the checks to say what is wrong), well after
/// any transition (the default package's 100 ms).
fn drawn(gpu: &mut GpuFixture, ready: impl Fn(&Image8) -> bool) -> Image8 {
    let renderer = gpu.renderer();
    let mut last = None;
    for _ in 0..2_000 {
        let later = crate::app::clock::MonotonicClock
            .now()
            .checked_add(Duration::from_millis(500))
            .unwrap_or(MonoTime::ORIGIN);
        gpu.fixture().settle(&mut []).expect("settled");
        let _ran = gpu
            .fixture()
            .state_mut()
            .run_ui_paint(&mut *renderer.borrow_mut());
        let _committed = gpu.present_at(later);
        let image = gpu.read_output();
        if ready(&image) {
            return image;
        }
        last = Some(image);
        std::thread::sleep(Duration::from_millis(5));
    }
    last.expect("a frame read")
}

/// The long title of `frame` in `image` is drawn and cut to the room left of the minimize
/// button.
fn check_title_cut(image: &Image8, scale: Scale120, frame: Framed, name: &str) {
    title_fills_its_room(image, scale, frame).unwrap_or_else(|e| panic!("{name}: {e}"));
}

/// Focuses window `id`, or no window, as the policy's focus moves: the decorations are told
/// (`tell_focus_change`).
fn focus(gpu: &mut GpuFixture, id: WindowId, focused: bool) {
    let state = gpu.fixture().state_mut();
    let before = state.windows().focus();
    state.apply_effect(Effect::Wm(WmOp::Focus(focused.then_some(id))));
    state.tell_focus_change(before);
}

const SCALES: [u32; 5] = [120, 150, 180, 210, 240];

/// Checks the decoration of the window `id` (its own `toplevel`) at the five scales, focused
/// and not, then with a long title.
fn check_decoration(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    id: WindowId,
    what: &str,
) {
    let frame = PLACED;
    for wire in SCALES {
        let scale = Scale120::from_wire(wire).expect("a scale");
        gpu.set_output(OUTPUT.0, OUTPUT.1, scale);
        for focused in [true, false] {
            focus(gpu, id, focused);
            let image = drawn(gpu, |image| {
                wayfire_look(image, scale, frame, focused, false).is_ok()
            });
            let name = format!("{what}-{wire}-{}", if focused { "focused" } else { "not" });
            wayfire_look(&image, scale, frame, focused, false)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    let scale = Scale120::from_wire(150).expect("a scale");
    gpu.set_output(OUTPUT.0, OUTPUT.1, scale);
    let long = "a title much longer than the room its buttons leave it, ".repeat(4);
    client.set_title(toplevel, &long).expect("a title");
    client.commit(toplevel).expect("committed");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    // The long title fills its room (the short one ends near 80).
    let image = drawn(gpu, |image| {
        title_fills_its_room(image, scale, frame).is_ok()
    });
    check_title_cut(&image, scale, frame, what);
}

/// The window `id` (its own `toplevel`, titled long) takes the configure it was sent: a
/// white buffer of its size, which it returns.
fn take_configure(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
) -> (i32, i32) {
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let asked = client.last_configure(toplevel).expect("a configure");
    assert!(asked.maximized, "the configure says maximized: {asked:?}");
    let (width, height) = asked.size;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("acked");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    gpu.fixture().settle(&mut [client]).expect("settled");
    asked.size
}

/// Maximizes the window `id` (its own `toplevel`, titled long by [`check_decoration`]) and
/// checks it at the five scales, focused and not: it fills the output with the same insets
/// as before (by window state only), Wayfire's look with the restore button, its title cut.
fn check_maximized(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    id: WindowId,
    what: &str,
) {
    gpu.fixture()
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Maximized)));
    let _first = take_configure(gpu, client, toplevel);
    for wire in SCALES {
        let scale = Scale120::from_wire(wire).expect("a scale");
        gpu.set_output(OUTPUT.0, OUTPUT.1, scale);
        let size = take_configure(gpu, client, toplevel);
        // The output's logical size less the insets, rounded (480x240 at 1.75 is
        // 274.29x137.14 logical).
        let k = scale.as_f64();
        let want = (
            (f64::from(OUTPUT.0) / k - 2.0 * SIDE).round() as i32,
            (f64::from(OUTPUT.1) / k - TOP - SIDE).round() as i32,
        );
        assert_eq!(size, want, "{what}-{wire}: the maximized client's size");
        let frame = Framed {
            at: (0.0, 0.0),
            client: (f64::from(size.0), f64::from(size.1)),
        };
        for focused in [true, false] {
            focus(gpu, id, focused);
            // The title is set again for its new room (the text worker's raster comes later):
            // it fills that room, not the one before.
            let image = drawn(gpu, |image| {
                wayfire_look(image, scale, frame, focused, true).is_ok()
                    && title_fills_its_room(image, scale, frame).is_ok()
            });
            let name = format!(
                "{what}-maximized-{wire}-{}",
                if focused { "focused" } else { "not" }
            );
            wayfire_look(&image, scale, frame, focused, true)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            check_title_cut(&image, scale, frame, &name);
        }
    }
}

/// The emergency frame (no host, nothing kept), Wayfire's look at five scales, focused and
/// not, its title cut, and maximized.
#[test]
fn the_emergency_frame_at_five_scales_and_its_title_cut() {
    let mut gpu = GpuFixture::new("the_emergency_frame_at_five_scales_and_its_title_cut");
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id) = map(&mut gpu, &mut client, "kokeWM");
    assert!(gpu.fixture().state().decoration_is_ui(id));
    check_decoration(&mut gpu, &mut client, toplevel, id, "emergency");
    check_maximized(&mut gpu, &mut client, toplevel, id, "emergency");
    assert!(gpu.fixture().state().shows_emergency_frame(id));

    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// The default package's tree (as the copy's default stage draws it: the wire fixture 3, the
/// C# default package's bytes), the same look at five scales, focused and not (after its
/// 100 ms), its title cut, and maximized.
#[test]
fn the_default_package_s_tree_at_five_scales_and_its_title_cut() {
    let mut gpu = GpuFixture::new("the_default_package_s_tree_at_five_scales_and_its_title_cut");
    let tree = Arc::new(crate::app::ui::convert::tree(&default_package()).expect("a tree"));
    gpu.fixture().state_mut().set_own_decoration(Some(tree));
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id) = map(&mut gpu, &mut client, "kokeWM");
    assert!(
        gpu.fixture().state().decoration_is_ui(id)
            && !gpu.fixture().state().shows_emergency_frame(id),
        "the default package's tree"
    );
    check_decoration(&mut gpu, &mut client, toplevel, id, "default");
    check_maximized(&mut gpu, &mut client, toplevel, id, "default");
    assert!(!gpu.fixture().state().shows_emergency_frame(id));

    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}
