// SPDX-License-Identifier: GPL-3.0-or-later
//! K4''s L3 (judgment-log 142.6, S6: T-K4.2, T-K4.3; feature `gpu-tests`, run through
//! `scripts/check-gpu.sh`): a WINDOW node's card drawn large shows its window's own layer, and
//! a small one keeps its mipped thumbnail, read back by an independent device. The window is a
//! single-pixel checker (white where x + y is even, black elsewhere: any blur greys it), its
//! frame at an odd logical position (half a physical pixel off the grid at 1.5, as 3 in 4 of
//! the user's windows on DP-2), on a declared mode's opaque `#1A1A1AFF`.
//!
//! - T-K4.2: a card mapped onto its window's own place (OPEN 0's identity) draws exactly the
//!   pixels the window drew in place, at the scales 1 and 1.5 (its layer sampled 1:1, resting
//!   where the window's surface tree is drawn: D5). The half-size thumbnail's 2x magnification
//!   greys the checker, and an unsnapped rest at 1.5 blends neighbouring pixels.
//! - T-K4.3: a card at 0.4 of its window keeps its thumbnail, sampled through its mips: an
//!   even grey (the layer sampled 2.5:1 without mips would alias into a pattern of greys).
//! - T-K4.8 (judgment-log 142.10, the part-2 reader's M1): once the pool refuses an image, a
//!   large card keeps showing its layer while nothing asks for it any more, so that the layer
//!   is forgotten within a maintenance period, and the card then shows its thumbnail.
//! - F2b-a-1 of the m8 R2 review (J-10881): the refused frames ask for no other, and the pool's
//!   maintenance that takes images back wakes the still overview once, whose card then shows
//!   its thumbnail; the image a card's turn leased and let go when its layer was refused wakes
//!   nothing (W7C-R3-1).

use std::collections::BTreeSet;

use koke_geom::{GlobalLogical, Homography, OutputPhysical, Rect, Scale120};
use koke_render::RenderError;
use koke_render::reference::Image8;
use koke_time::Clock as _;

use super::{after, close, grouped, open};
use crate::app::clock::MonotonicClock;
use crate::app::overview::declared::mode::{Source, View};
use crate::app::overview_draw::tests::modes::{Look, mode, rect, template, unit_onto};
use crate::app::policy::bridge::Effect;
use crate::elements::declared::{NodeContent, NodePicture};
use crate::elements::scene::SceneSnapshot;
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::vk_smithay::VkSmithayError;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The desk: 256 × 160 logical px.
const DESK: (i32, i32) = (256, 160);
/// The window's client area: a 64 × 48 checker.
const WINDOW: (i32, i32) = (64, 48);
/// Where its frame rests: odd logical px (91.5 and 55.5 physical at 1.5).
const AT: (f64, f64) = (61.0, 37.0);

/// The fixture on a desk of [`DESK`] at `scale`, the heavy effects' trials bypassed.
pub(super) fn desk(test: &str, scale: Scale120) -> GpuFixture {
    let mut gpu = GpuFixture::new(test);
    gpu.fixture().bypass_trial_markers();
    let k = scale.as_f64();
    let (w, h) = (f64::from(DESK.0) * k, f64::from(DESK.1) * k);
    gpu.set_output(w as i32, h as i32, scale);
    gpu
}

/// Maps a [`WINDOW`] checker of `client` (the client decorates it: its card is of its raw
/// layer), its frame at [`AT`]; its id and its toplevel.
pub(super) fn checker(gpu: &mut GpuFixture, client: &mut TestClient) -> (WindowId, ClientToplevel) {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.commit(toplevel).expect("the initial commit");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let (width, height) = WINDOW;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Checker { width, height })
        .expect("mapped");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let state = gpu.fixture().state_mut();
    let id = state.windows().focus().expect("the new window");
    let size = state.windows().rect(id).expect("its frame").size();
    let frame = Rect::new(koke_geom::Point::new(AT.0, AT.1), size).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(id, frame)));
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    (id, toplevel)
}

/// Window `id`'s frame, and where the output draws it (its edges snapped, physical px).
pub(super) fn frame_of(
    gpu: &mut GpuFixture,
    id: WindowId,
) -> (Rect<f64, GlobalLogical>, Rect<i32, OutputPhysical>) {
    let frame = gpu.fixture().state().windows().rect(id).expect("its frame");
    let drawn = gpu.frame().rect_to_physical(frame).expect("on the grid");
    (frame, drawn)
}

/// Where the output's physical space shows `frame` (logical), unsnapped: the item's
/// rectangle a WINDOW node's unit square is put on.
pub(super) fn item_rect(
    gpu: &GpuFixture,
    frame: Rect<f64, GlobalLogical>,
) -> Rect<f64, OutputPhysical> {
    let k = gpu.frame().scale().as_f64();
    rect(
        frame.left() * k,
        frame.top() * k,
        frame.width() * k,
        frame.height() * k,
    )
}

/// The pictures of `scene`'s declared mode, node by node, window by window.
pub(super) fn pictures(scene: &SceneSnapshot) -> Vec<Option<NodePicture>> {
    let declared = scene.declared.as_ref().expect("the declared mode");
    (declared.nodes.iter())
        .flat_map(|node| match &node.content {
            NodeContent::Thumbnails { windows, .. } => windows.as_slice(),
            NodeContent::Face { .. } => &[],
        })
        .map(|w| w.picture.clone())
        .collect()
}

/// Opens a mode of the output's windows drawing each by a WINDOW node mapped by `map` (its
/// unit square onto the output) and draws its first frame: the scene as the runtime prepared
/// it, and the output read back.
fn shown(
    gpu: &mut GpuFixture,
    map: Homography<OutputPhysical, OutputPhysical>,
) -> (SceneSnapshot, Image8) {
    open(
        gpu,
        mode(
            Source::OutputWindows,
            vec![template(View::Window, true, 0)],
            &[Look::once(map)],
        ),
    );
    let scene = gpu.present_prepared_at(after(MonotonicClock.now(), 20));
    (scene, gpu.read_output())
}

/// A pixel where two images differ: its x and y, and the two pixels.
pub(super) type Difference = (i32, i32, [u8; 4], [u8; 4]);

/// The pixels of `image` that differ from `other`'s within `area` by more than `by` in a
/// channel: how many, and the first few.
pub(super) fn differing(
    image: &Image8,
    other: &Image8,
    area: Rect<i32, OutputPhysical>,
    by: u8,
) -> (usize, Vec<Difference>) {
    let mut count = 0;
    let mut first = Vec::new();
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let (a, b) = (
                image.rgba(x as u32, y as u32),
                other.rgba(x as u32, y as u32),
            );
            if a.iter().zip(&b).take(3).any(|(p, q)| p.abs_diff(*q) > by) {
                count += 1;
                if first.len() < 6 {
                    first.push((x, y, a, b));
                }
            }
        }
    }
    (count, first)
}

/// T-K4.2 (judgment-log 142.6, K4'; D5 of 142.1): a full-size card is as sharp as its window,
/// at the scales 1 and 1.5. A WINDOW node mapping its window's item rectangle onto itself (the
/// switcher's OPEN 0) draws, over every pixel the window covered in place, exactly what the
/// window drew there (within 1 of 255 a channel): its window's own layer, sampled 1:1 and
/// resting where the window's surface tree is drawn (the output's pixel grid), not the
/// half-size thumbnail magnified twice, nor a rest half a pixel off at 1.5.
#[test]
fn a_full_size_card_is_as_sharp_as_its_window() {
    for wire in [120, 180] {
        let scale = Scale120::from_wire(wire).expect("a scale");
        let mut gpu = desk(
            &format!("a_full_size_card_is_as_sharp_as_its_window_{wire}"),
            scale,
        );
        let mut client = gpu.fixture().connect().expect("a client");
        let (id, _) = checker(&mut gpu, &mut client);
        grouped(&mut gpu, 1, 1, &[(id, 1)]);
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        assert!(gpu.present(), "{wire}: the desktop");
        let in_place = gpu.read_output();
        let (frame, drawn) = frame_of(&mut gpu, id);
        let white = in_place.rgba(drawn.left() as u32, drawn.top() as u32);
        let black = in_place.rgba(drawn.left() as u32 + 1, drawn.top() as u32);
        if wire == 120 {
            assert!(
                white[..3] == [255; 3] && black[..3] == [0; 3],
                "{wire}: the checker in place: {white:?} {black:?}"
            );
        }

        let item = item_rect(&gpu, frame);
        let (scene, card) = shown(&mut gpu, unit_onto(item));
        let path = (gpu.env().artifact_dir()).join(format!("full-size-card-{wire}.ppm"));
        koke_render::reference::write_ppm(&path, &card)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let (count, first) = differing(&card, &in_place, drawn, 1);
        assert_eq!(
            count,
            0,
            "{wire}: the card differs from the window in place at {count} of {} px \
             (x, y, card, in place): {first:?}",
            drawn.width() * drawn.height()
        );
        let [Some(picture)] = &pictures(&scene)[..] else {
            panic!("{wire}: one card");
        };
        assert!(
            matches!(picture, NodePicture::Layer(_)),
            "{wire}: drawn from its window's layer"
        );
        assert_eq!(gpu.thumbnails_kept(), 0, "{wire}: no thumbnail copied");
        close(&mut gpu);
        assert!(gpu.present_at(after(MonotonicClock.now(), 20)), "a frame");
        drop(client);
        gpu.fixture().settle(&mut []).expect("settled");
        gpu.settle();
        gpu.finish();
    }
}

/// T-K4.3 (judgment-log 142.6, K4'; a pin): a small card keeps its mipped thumbnail. A
/// WINDOW card at 0.4 of its window (below K4''s 0.5) shows the thumbnail copied from the
/// window's layer, sampled through its mips: inside the card (a pixel in from its edges) the
/// checker is an even grey, every pixel within 3 of the others. Its window's layer, sampled
/// 2.5:1 without mips, would alias it into stripes of greys apart by far more.
#[test]
fn a_small_card_keeps_its_mipped_thumbnail() {
    let mut gpu = desk("a_small_card_keeps_its_mipped_thumbnail", Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let (id, _) = checker(&mut gpu, &mut client);
    grouped(&mut gpu, 1, 1, &[(id, 1)]);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "the desktop");
    gpu.read_output();
    let (frame, _) = frame_of(&mut gpu, id);
    let item = item_rect(&gpu, frame);
    let card = rect(150.0, 90.0, item.width() * 0.4, item.height() * 0.4);
    let (scene, image) = shown(&mut gpu, unit_onto(card));
    let path = (gpu.env().artifact_dir()).join("small-card.ppm");
    koke_render::reference::write_ppm(&path, &image)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let [Some(picture)] = &pictures(&scene)[..] else {
        panic!("one card");
    };
    let (mut low, mut high) = (u8::MAX, u8::MIN);
    for y in (card.top() as u32 + 1)..(card.bottom() as u32 - 1) {
        for x in (card.left() as u32 + 1)..(card.right() as u32 - 1) {
            let p = image.rgba(x, y);
            low = low.min(p[0]).min(p[1]).min(p[2]);
            high = high.max(p[0]).max(p[1]).max(p[2]);
        }
    }
    assert!(
        high - low <= 3 && low > 40 && high < 250,
        "an even grey inside the card: from {low} to {high}"
    );
    assert!(
        matches!(picture, NodePicture::Thumbnail(_)),
        "drawn from its thumbnail"
    );
    assert_eq!(gpu.thumbnails_kept(), 1, "its thumbnail");
    close(&mut gpu);
    assert!(gpu.present_at(after(MonotonicClock.now(), 20)), "a frame");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// T-K4.8 (judgment-log 142.10; the part-2 drawing reader's M1): K4''s stand-down does not jam
/// the pool. Two large cards on their layers; with the pool's budget at 0, the second window
/// grows (its picture needs a new image: refused), and K4' stands down. The first card then
/// wants its thumbnail, whose image the pool refuses before its layer is asked for: it shows
/// its layer as it is (peeked at), and after one maintenance period in which nothing asked for
/// it, the layer is forgotten. With the budget back, the card shows its thumbnail at the next
/// frame. The host releases each frame's buffer, as a host does: the fake host holds them all
/// until told, and the chain's four would run out at the fifth frame. Each scene is dropped once
/// it is checked, as a frame lets go of its scene.
#[test]
fn a_stood_down_card_lets_its_layer_go_back_to_the_pool() {
    let mut gpu = desk(
        "a_stood_down_card_lets_its_layer_go_back_to_the_pool",
        Scale120::ONE,
    );
    let mut client = gpu.fixture().connect().expect("a client");
    let (first, _) = checker(&mut gpu, &mut client);
    let (second, grows) = checker(&mut gpu, &mut client);
    let state = gpu.fixture().state_mut();
    let size = state.windows().rect(second).expect("its frame").size();
    let away = Rect::new(koke_geom::Point::new(150.0, 90.0), size).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(second, away)));
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    grouped(&mut gpu, 1, 1, &[(first, 1), (second, 1)]);
    assert!(gpu.present(), "the desktop");
    gpu.release_host_buffers();
    let window_of = |gpu: &mut GpuFixture, id: WindowId| {
        (gpu.fixture().state().windows().get(id))
            .expect("it")
            .window()
            .clone()
    };
    let first_window = window_of(&mut gpu, first);
    let picture_of = |scene: &SceneSnapshot| {
        let declared = scene.declared.as_ref().expect("the declared mode");
        (declared.nodes.iter())
            .flat_map(|node| match &node.content {
                NodeContent::Thumbnails { windows, .. } => windows.as_slice(),
                NodeContent::Face { .. } => &[],
            })
            .find(|w| w.window == first_window)
            .and_then(|w| w.picture.clone())
    };
    let places: Vec<_> = [first, second]
        .into_iter()
        .map(|id| {
            let (frame, _) = frame_of(&mut gpu, id);
            unit_onto(item_rect(&gpu, frame))
        })
        .collect();
    open(
        &mut gpu,
        mode(
            Source::OutputWindows,
            vec![template(View::Window, true, 0)],
            &[Look::each(places)],
        ),
    );
    let t = MonotonicClock.now();
    let scene = gpu.present_prepared_at(after(t, 20));
    gpu.release_host_buffers();
    assert!(
        matches!(picture_of(&scene), Some(NodePicture::Layer(_))),
        "large: its layer"
    );
    drop(scene);
    gpu.end_window_layers_period();
    // The scene of the frame before: its frame may be skipped; its preparation asks for the
    // layer again within the period.
    let again = gpu.prepared_scene_at(after(t, 40));
    gpu.present_scene(&again);
    drop(again);
    gpu.release_host_buffers();
    gpu.end_window_layers_period();

    let renderer = gpu.renderer();
    renderer.borrow_mut().set_offscreen_budget(0);
    let (width, height) = (160, 120);
    client
        .attach_shm(grows, ShmContents::Checker { width, height })
        .expect("grown");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let refused = gpu.prepared_scene_at(after(t, 60));
    gpu.present_scene(&refused);
    gpu.release_host_buffers();
    assert!(
        matches!(picture_of(&refused), Some(NodePicture::Layer(_))),
        "the frame of the refusal: still its layer"
    );
    drop(refused);
    gpu.end_window_layers_period();
    let stood_down = gpu.prepared_scene_at(after(t, 80));
    gpu.present_scene(&stood_down);
    gpu.release_host_buffers();
    assert!(
        matches!(picture_of(&stood_down), Some(NodePicture::Layer(_))),
        "stood down, its thumbnail refused: its layer as it is"
    );
    drop(stood_down);
    gpu.end_window_layers_period();
    assert_eq!(
        gpu.window_layers(),
        0,
        "nothing asked for the layer: it is forgotten"
    );

    renderer
        .borrow_mut()
        .set_offscreen_budget(koke_render::Renderer::OFFSCREEN_BUDGET);
    drop(renderer);
    let back = gpu.present_prepared_at(after(t, 100));
    gpu.release_host_buffers();
    assert!(
        matches!(picture_of(&back), Some(NodePicture::Thumbnail(_))),
        "its thumbnail once the pool has room: {:?}",
        picture_of(&back).is_some()
    );
    close(&mut gpu);
    assert!(gpu.present_at(after(t, 120)), "a frame");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// F2b-a-1 of the m8 R2 review (J-10881): a still overview whose pictures the pool refused is
/// woken once when the pool's maintenance gives images back. As T-K4.8: two large cards on their
/// layers; with the pool's budget at 0 the second window grows (refused), K4' stands down, and
/// the first card's thumbnail is refused too (it shows its layer as it is); neither frame asks
/// for another. The layers nothing asked for are forgotten (given back at the caches' sweep);
/// with the budget back, of three maintenances of the pool (each after the GPU is waited for and
/// the caches swept, as the session's), the first, which takes the images back, asks the output
/// for one frame and the others for none (each round checked: W7C-R3-2). In that frame the card
/// shows its thumbnail.
#[test]
fn a_still_overview_is_woken_once_when_the_pool_gives_images_back() {
    let mut gpu = desk(
        "a_still_overview_is_woken_once_when_the_pool_gives_images_back",
        Scale120::ONE,
    );
    let mut client = gpu.fixture().connect().expect("a client");
    let (first, _) = checker(&mut gpu, &mut client);
    let (second, grows) = checker(&mut gpu, &mut client);
    let state = gpu.fixture().state_mut();
    let size = state.windows().rect(second).expect("its frame").size();
    let away = Rect::new(koke_geom::Point::new(150.0, 90.0), size).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(second, away)));
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    grouped(&mut gpu, 1, 1, &[(first, 1), (second, 1)]);
    assert!(gpu.present(), "the desktop");
    gpu.release_host_buffers();
    let output = gpu.fixture().output_id();
    let first_window = (gpu.fixture().state().windows().get(first))
        .expect("it")
        .window()
        .clone();
    let picture_of = |scene: &SceneSnapshot| {
        let declared = scene.declared.as_ref().expect("the declared mode");
        (declared.nodes.iter())
            .flat_map(|node| match &node.content {
                NodeContent::Thumbnails { windows, .. } => windows.as_slice(),
                NodeContent::Face { .. } => &[],
            })
            .find(|w| w.window == first_window)
            .and_then(|w| w.picture.clone())
    };
    let places: Vec<_> = [first, second]
        .into_iter()
        .map(|id| {
            let (frame, _) = frame_of(&mut gpu, id);
            unit_onto(item_rect(&gpu, frame))
        })
        .collect();
    open(
        &mut gpu,
        mode(
            Source::OutputWindows,
            vec![template(View::Window, true, 0)],
            &[Look::each(places)],
        ),
    );
    let t = MonotonicClock.now();
    let scene = gpu.present_prepared_at(after(t, 20));
    gpu.release_host_buffers();
    assert!(
        matches!(picture_of(&scene), Some(NodePicture::Layer(_))),
        "large: its layer"
    );
    drop(scene);
    gpu.end_window_layers_period();
    let again = gpu.prepared_scene_at(after(t, 40));
    gpu.present_scene(&again);
    drop(again);
    gpu.release_host_buffers();
    gpu.end_window_layers_period();

    let renderer = gpu.renderer();
    renderer.borrow_mut().set_offscreen_budget(0);
    let (width, height) = (160, 120);
    client
        .attach_shm(grows, ShmContents::Checker { width, height })
        .expect("grown");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let refused = gpu.prepared_scene_at(after(t, 60));
    gpu.present_scene(&refused);
    gpu.release_host_buffers();
    drop(refused);
    gpu.end_window_layers_period();
    let stood_down = gpu.prepared_scene_at(after(t, 80));
    gpu.present_scene(&stood_down);
    gpu.release_host_buffers();
    assert!(
        matches!(picture_of(&stood_down), Some(NodePicture::Layer(_))),
        "stood down, its thumbnail refused: its layer as it is"
    );
    drop(stood_down);
    assert!(
        !gpu.fixture().state().declared_draw_needs_frame(output),
        "the refused frames ask for no other"
    );
    gpu.end_window_layers_period();
    assert_eq!(gpu.window_layers(), 0, "the layers are forgotten");

    renderer
        .borrow_mut()
        .set_offscreen_budget(koke_render::Renderer::OFFSCREEN_BUDGET);
    drop(renderer);
    let _ = gpu.fixture().state_mut().take_redraw();
    let mut woken = Vec::new();
    for _ in 0..3 {
        gpu.settle();
        gpu.maintain_offscreen(MonotonicClock.now());
        let asked = gpu.fixture().state_mut().take_redraw().animating;
        assert!(asked.is_subset(&BTreeSet::from([output])), "{asked:?}");
        woken.push(asked.contains(&output));
    }
    assert_eq!(
        woken,
        [true, false, false],
        "woken once, at the first maintenance, which took the images back (W7C-R3-2)"
    );
    let back = gpu.present_prepared_at(after(t, 100));
    gpu.release_host_buffers();
    assert!(
        matches!(picture_of(&back), Some(NodePicture::Thumbnail(_))),
        "the frame woken: its thumbnail ({:?})",
        picture_of(&back).is_some()
    );
    drop(back);
    close(&mut gpu);
    assert!(gpu.present_at(after(t, 120)), "a frame");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// W7C-R3-1's wiring (tests-docs m3 of the W7 review; its CPU guard is the L0
/// `app::thumbnails::tests::the_images_a_refused_overview_let_go_do_not_end_its_wait`): a small
/// card's turn leases its thumbnail's image, the pool refuses its layer, and the turn lets the
/// image go: it comes back at the next maintenance, and that is no room the refusal waits for.
/// With the pool emptied, its budget is what it holds in use and one thumbnail's image (both
/// told by its refusal of that image at a budget of 0), so that the card's image is leased and
/// its layer is not. The refused frame asks for no other, and of three maintenances (each after
/// the GPU is waited for and the caches swept), the first takes the image back alone and none
/// asks the output for a frame.
#[test]
fn a_thumbnail_image_let_go_for_its_refused_layer_wakes_no_frame() {
    let mut gpu = desk(
        "a_thumbnail_image_let_go_for_its_refused_layer_wakes_no_frame",
        Scale120::ONE,
    );
    let mut client = gpu.fixture().connect().expect("a client");
    let (id, _) = checker(&mut gpu, &mut client);
    grouped(&mut gpu, 1, 1, &[(id, 1)]);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "the desktop");
    gpu.release_host_buffers();
    let output = gpu.fixture().output_id();
    let (frame, _) = frame_of(&mut gpu, id);
    let item = item_rect(&gpu, frame);
    let card = rect(150.0, 90.0, item.width() * 0.4, item.height() * 0.4);

    gpu.forget_window_layers();
    gpu.settle();
    gpu.maintain_offscreen(MonotonicClock.now());
    let renderer = gpu.renderer();
    renderer.borrow_mut().set_offscreen_budget(0);
    let probe = (renderer.borrow_mut()).thumbnail_target(smithay::utils::Size::from(WINDOW), None);
    let Err(VkSmithayError::Render(RenderError::OverBudget { needed, in_use, .. })) = probe else {
        panic!("the pool refuses a thumbnail's image at a budget of 0: {probe:?}");
    };
    renderer.borrow_mut().set_offscreen_budget(in_use + needed);
    drop(renderer);

    open(
        &mut gpu,
        mode(
            Source::OutputWindows,
            vec![template(View::Window, true, 0)],
            &[Look::once(unit_onto(card))],
        ),
    );
    let refused = gpu.present_prepared_at(after(MonotonicClock.now(), 20));
    gpu.release_host_buffers();
    assert!(
        matches!(&pictures(&refused)[..], [None]),
        "its layer refused: no picture"
    );
    drop(refused);
    assert!(
        !gpu.fixture().state().declared_draw_needs_frame(output),
        "the refused frame asks for no other"
    );
    assert_eq!(gpu.thumbnails_kept(), 0, "its thumbnail let go");
    let _ = gpu.fixture().state_mut().take_redraw();
    for round in 0..3 {
        gpu.settle();
        gpu.maintain_offscreen(MonotonicClock.now());
        if round == 0 {
            let stats = gpu.renderer().borrow().offscreen_stats();
            assert_eq!(
                (stats.returning, stats.idle),
                (0, 1),
                "the image the turn let go came back alone"
            );
        }
        let asked = gpu.fixture().state_mut().take_redraw().animating;
        assert!(
            !asked.contains(&output),
            "maintenance {round}: no frame asked of the overview's output: {asked:?}"
        );
    }

    gpu.renderer()
        .borrow_mut()
        .set_offscreen_budget(koke_render::Renderer::OFFSCREEN_BUDGET);
    close(&mut gpu);
    assert!(gpu.present_at(after(MonotonicClock.now(), 40)), "a frame");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// Maps a [`WINDOW`] checker of `client` whose xdg geometry is `geometry` (x, y, w, h: the
/// client draws past it, as a client-side shadow), its frame at `at`; its id and its toplevel.
fn checker_within(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    geometry: [i32; 4],
    at: (f64, f64),
) -> (WindowId, ClientToplevel) {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.commit(toplevel).expect("the initial commit");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    client
        .set_window_geometry(toplevel, geometry)
        .expect("a geometry");
    let (width, height) = WINDOW;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Checker { width, height })
        .expect("mapped");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let state = gpu.fixture().state_mut();
    let id = state.windows().focus().expect("the new window");
    let size = state.windows().rect(id).expect("its frame").size();
    let frame = Rect::new(koke_geom::Point::new(at.0, at.1), size).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(id, frame)));
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    (id, toplevel)
}

/// F3-3 of the m8 R2 review (T-K4.2's shape at 1.5; its L2 is
/// `overview_draw::tests::fixture::a_cards_clip_is_where_its_picture_shows_its_window`): a
/// full-size card of a window whose geometry starts 1 logical px into its surface, its frame at
/// (20, 20), shows over every pixel its picture gives its geometry (from its surface tree's
/// origin snapped to 29 and its geometry's corner 2 px into it: [31, 124) × [31, 100)),
/// last column and row included, exactly what the window drew there in place (within 1 of 255
/// a channel). Cut around its item's rectangle unsnapped ([30, 123) × [30, 99)), the card shows
/// the background in its last column and row.
#[test]
fn a_full_size_card_shows_its_windows_geometry_where_its_picture_rests() {
    let scale = Scale120::from_wire(180).expect("a scale");
    let mut gpu = desk(
        "a_full_size_card_shows_its_windows_geometry_where_its_picture_rests",
        scale,
    );
    let mut client = gpu.fixture().connect().expect("a client");
    let (id, _) = checker_within(&mut gpu, &mut client, [1, 1, 62, 46], (20.0, 20.0));
    grouped(&mut gpu, 1, 1, &[(id, 1)]);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "the desktop");
    let in_place = gpu.read_output();
    let (frame, _) = frame_of(&mut gpu, id);
    let item = item_rect(&gpu, frame);
    assert_eq!(item, rect(30.0, 30.0, 93.0, 69.0), "the item, unsnapped");

    let (scene, card) = shown(&mut gpu, unit_onto(item));
    let path = (gpu.env().artifact_dir()).join("full-size-card-within-its-surface.ppm");
    koke_render::reference::write_ppm(&path, &card)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let [Some(picture)] = &pictures(&scene)[..] else {
        panic!("one card");
    };
    assert!(
        matches!(picture, NodePicture::Layer(_)),
        "drawn from its window's layer"
    );
    let geometry = Rect::<i32, OutputPhysical>::new(
        koke_geom::Point::new(31, 31),
        koke_geom::Size::new(93, 69).expect("a size"),
    )
    .expect("its geometry's pixels");
    let (count, first) = differing(&card, &in_place, geometry, 1);
    assert_eq!(
        count,
        0,
        "the card differs from the window in place at {count} of {} px (x, y, card, in \
         place): {first:?}",
        geometry.width() * geometry.height()
    );
    close(&mut gpu);
    assert!(gpu.present_at(after(MonotonicClock.now(), 20)), "a frame");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// F2b-a-2 of the m8 R2 review (its CPU half: `window_layers::tests`'
/// `an_origin_moved_alone_keeps_the_raw_layers_revision_and_moves_its_geometry`): a small
/// card's thumbnail kept at its revision rests by its window's geometry now. The window's
/// geometry starts 4 px into its surface; the client moves its origin to the surface's corner
/// without a new buffer (its frame stays where it rests: its surfaces move 4 px right and
/// down). The next frame keeps the thumbnail (the same key: nothing copied again) and rests it
/// 4 px right and down, where its window's surfaces are now; resting by the geometry it was
/// drawn with, it would stay where it was.
#[test]
fn a_kept_thumbnail_rests_by_its_windows_geometry_now() {
    let mut gpu = desk(
        "a_kept_thumbnail_rests_by_its_windows_geometry_now",
        Scale120::ONE,
    );
    let mut client = gpu.fixture().connect().expect("a client");
    let (id, toplevel) = checker_within(&mut gpu, &mut client, [4, 4, 56, 40], AT);
    grouped(&mut gpu, 1, 1, &[(id, 1)]);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "the desktop");
    gpu.read_output();
    let (frame, _) = frame_of(&mut gpu, id);
    let item = item_rect(&gpu, frame);
    let card = rect(150.0, 90.0, item.width() * 0.4, item.height() * 0.4);
    let (first, _) = shown(&mut gpu, unit_onto(card));
    let thumbnail = |scene: &SceneSnapshot| match &pictures(scene)[..] {
        [Some(NodePicture::Thumbnail(thumbnail))] => thumbnail.clone(),
        other => panic!("one card on its thumbnail: {}", other.len()),
    };
    let before = thumbnail(&first);
    drop(first);

    client
        .set_window_geometry(toplevel, [0, 0, 56, 40])
        .expect("a geometry");
    client.commit(toplevel).expect("a commit without a buffer");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let (moved_frame, _) = frame_of(&mut gpu, id);
    assert_eq!(moved_frame, frame, "its frame rests where it was");
    let next = gpu.present_prepared_at(after(MonotonicClock.now(), 40));
    let after_move = thumbnail(&next);
    drop(next);
    assert_eq!(after_move.key, before.key, "kept: nothing copied again");
    let moved = (
        after_move.rest.left() - before.rest.left(),
        after_move.rest.top() - before.rest.top(),
    );
    assert!(
        (moved.0 - 4.0).abs() < 1e-9 && (moved.1 - 4.0).abs() < 1e-9,
        "it rests where its window's surfaces are now: moved by {moved:?}"
    );
    close(&mut gpu);
    assert!(gpu.present_at(after(MonotonicClock.now(), 60)), "a frame");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// F2b-a-3 of the m8 R2 review (its CPU half: `window_layers::tests`'
/// `a_layer_kept_at_an_earlier_revision_keeps_the_decodes_it_was_drawn_with`): a large card
/// that shows its layer as it was adapts it from the decodes it was drawn with. As T-K4.8: two
/// large cards on their layers, the first of a window tagged PQ on BT.2020 (its layer's decodes
/// PQ's); with the pool's budget at 0 the second window grows (refused) and K4' stands down.
/// The first window then drops its description: the next frame its card wants its thumbnail,
/// whose image the pool refuses, and it shows its layer as it is (peeked at: an earlier
/// revision of the same size), whose decodes are still those it was drawn with, not the
/// untagged window's now (which would adapt its PQ pixels as SDR).
#[test]
fn a_large_card_waiting_on_its_old_layer_adapts_it_as_it_was_drawn() {
    use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
        Primaries, RenderIntent, TransferFunction,
    };

    use crate::testkit::client::ParamsRequest;

    let mut gpu = desk(
        "a_large_card_waiting_on_its_old_layer_adapts_it_as_it_was_drawn",
        Scale120::ONE,
    );
    let mut client = gpu.fixture().connect().expect("a client");
    let manager = client.bind_color_manager(2).expect("a manager");
    let (first, tagged) = checker(&mut gpu, &mut client);
    let creator = client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
        ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
    ] {
        client.params(creator, request).expect("a request");
    }
    let pq = client.create_from_params(creator).expect("a create");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let color = client
        .get_color_surface(manager, tagged)
        .expect("a color surface");
    client
        .set_surface_description(color, pq, RenderIntent::Perceptual.into())
        .expect("tagged");
    client.commit(tagged).expect("the description");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let (second, grows) = checker(&mut gpu, &mut client);
    let state = gpu.fixture().state_mut();
    let size = state.windows().rect(second).expect("its frame").size();
    let away = Rect::new(koke_geom::Point::new(150.0, 90.0), size).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(second, away)));
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    grouped(&mut gpu, 1, 1, &[(first, 1), (second, 1)]);
    assert!(gpu.present(), "the desktop");
    gpu.release_host_buffers();
    let first_window = (gpu.fixture().state().windows().get(first))
        .expect("it")
        .window()
        .clone();
    let layer_of = |scene: &SceneSnapshot| {
        let declared = scene.declared.as_ref().expect("the declared mode");
        (declared.nodes.iter())
            .flat_map(|node| match &node.content {
                NodeContent::Thumbnails { windows, .. } => windows.as_slice(),
                NodeContent::Face { .. } => &[],
            })
            .find(|w| w.window == first_window)
            .and_then(|w| match &w.picture {
                Some(NodePicture::Layer(layer)) => Some((layer.revision, layer.decodes.clone())),
                _ => None,
            })
    };
    let places: Vec<_> = [first, second]
        .into_iter()
        .map(|id| {
            let (frame, _) = frame_of(&mut gpu, id);
            unit_onto(item_rect(&gpu, frame))
        })
        .collect();
    open(
        &mut gpu,
        mode(
            Source::OutputWindows,
            vec![template(View::Window, true, 0)],
            &[Look::each(places)],
        ),
    );
    let t = MonotonicClock.now();
    let scene = gpu.present_prepared_at(after(t, 20));
    gpu.release_host_buffers();
    let (drawn, pq_decodes) = layer_of(&scene).expect("large: its layer");
    assert!(!pq_decodes.is_empty(), "its layer's decodes: PQ's");
    drop(scene);

    let renderer = gpu.renderer();
    renderer.borrow_mut().set_offscreen_budget(0);
    let (width, height) = (160, 120);
    client
        .attach_shm(grows, ShmContents::Checker { width, height })
        .expect("grown");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let refused = gpu.prepared_scene_at(after(t, 40));
    gpu.present_scene(&refused);
    gpu.release_host_buffers();
    drop(refused);

    client
        .unset_surface_description(color)
        .expect("the description dropped");
    client.commit(tagged).expect("its commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let waiting = gpu.prepared_scene_at(after(t, 60));
    gpu.present_scene(&waiting);
    gpu.release_host_buffers();
    let (shown_revision, decodes) = layer_of(&waiting).expect("its layer as it is");
    drop(waiting);
    assert_eq!(shown_revision, drawn, "the layer as it was drawn");
    assert_eq!(
        decodes, pq_decodes,
        "adapted from the decodes it was drawn with"
    );

    renderer
        .borrow_mut()
        .set_offscreen_budget(koke_render::Renderer::OFFSCREEN_BUDGET);
    drop(renderer);
    close(&mut gpu);
    assert!(gpu.present_at(after(t, 80)), "a frame");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// ADR-045 decision 5: a card that waits to be drawn anew goes by the names its old picture was
/// drawn under, not by its window's: as T-K4.8, the first of two large cards goes back to a
/// thumbnail that the pool refuses, and shows its layer as it is. Its window has drawn anew
/// under another name since; the output's captures are not shown the window once a rule for the
/// old name is saved, and are again once the card shows what the window draws now.
#[test]
fn a_large_card_waiting_on_its_old_layer_goes_by_the_names_it_was_drawn_under() {
    use crate::config::ModContext;

    let mut gpu = desk(
        "a_large_card_waiting_on_its_old_layer_goes_by_the_names_it_was_drawn_under",
        Scale120::ONE,
    );
    let dir = tempfile::tempdir().expect("a directory");
    let configure = |gpu: &mut GpuFixture, rules: &str| {
        std::fs::write(dir.path().join("config.toml"), rules).expect("a file");
        let state = gpu.fixture().state_mut();
        state.start_config(Some(dir.path().to_owned()), ModContext::Tty);
        assert!(state.config_load().refused.is_none());
    };
    configure(&mut gpu, "");
    let mut client = gpu.fixture().connect().expect("a client");
    let (first, renamed) = checker(&mut gpu, &mut client);
    client.set_title(renamed, "My Bank").expect("a title");
    let (width, height) = WINDOW;
    let contents = ShmContents::Checker { width, height };
    client.attach_shm(renamed, contents).expect("drawn");
    let (second, grows) = checker(&mut gpu, &mut client);
    let state = gpu.fixture().state_mut();
    let size = state.windows().rect(second).expect("its frame").size();
    let away = Rect::new(koke_geom::Point::new(150.0, 90.0), size).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(second, away)));
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    grouped(&mut gpu, 1, 1, &[(first, 1), (second, 1)]);
    assert!(gpu.present(), "the desktop");
    gpu.release_host_buffers();
    let places: Vec<_> = [first, second]
        .into_iter()
        .map(|id| {
            let (frame, _) = frame_of(&mut gpu, id);
            unit_onto(item_rect(&gpu, frame))
        })
        .collect();
    open(
        &mut gpu,
        mode(
            Source::OutputWindows,
            vec![template(View::Window, true, 0)],
            &[Look::each(places)],
        ),
    );
    let t = MonotonicClock.now();
    gpu.present_prepared_at(after(t, 20));
    gpu.release_host_buffers();

    let renderer = gpu.renderer();
    renderer.borrow_mut().set_offscreen_budget(0);
    let (width, height) = (160, 120);
    client
        .attach_shm(grows, ShmContents::Checker { width, height })
        .expect("grown");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    gpu.present_prepared_at(after(t, 40));
    gpu.release_host_buffers();

    client.set_title(renamed, "News").expect("a title");
    client.attach_shm(renamed, contents).expect("drawn");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    configure(&mut gpu, "[[capture.hide]]\ntitle = \"*Bank*\"\n");
    let mut grim = gpu.fixture().connect().expect("a client");
    let mut ask = |gpu: &mut GpuFixture| {
        let capture = grim.capture_output("fixture-1", false).expect("a session");
        gpu.fixture().settle(&mut [&mut grim]).expect("settled");
        let (width, height) = DESK;
        grim.capture_frame(capture, width, height).expect("a frame");
        gpu.fixture().settle(&mut [&mut grim]).expect("settled");
    };
    ask(&mut gpu);
    let withheld = |scene: &SceneSnapshot| {
        let redacted = scene.redacted.first();
        redacted.map(|redacted| redacted.withheld.is_empty())
    };
    let waiting = gpu.prepared_scene_at(after(t, 60));
    assert_eq!(withheld(&waiting), Some(false), "its card shows My Bank");
    gpu.present_scene(&waiting);
    gpu.release_host_buffers();
    drop(waiting);

    renderer
        .borrow_mut()
        .set_offscreen_budget(koke_render::Renderer::OFFSCREEN_BUDGET);
    drop(renderer);
    ask(&mut gpu);
    let mut shown = gpu.prepared_scene_at(after(t, 80));
    assert_eq!(withheld(&shown), None, "its card shows News");
    assert!(!shown.captures.is_empty(), "the frame carries captures");
    shown.captures.clear();
    gpu.present_scene(&shown);
    drop(shown);
    close(&mut gpu);
    assert!(gpu.present_at(after(t, 100)), "a frame");
    drop((client, grim));
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}
