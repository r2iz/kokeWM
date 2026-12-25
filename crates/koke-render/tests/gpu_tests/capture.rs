// SPDX-License-Identifier: GPL-3.0-or-later
//! Captures of a frame's scene (m3-plan C2, ADR-010 decisions 2, 3, 7, 8 and 12): encodes
//! into a client's dmabuf and into the compositor's own image read back to host memory, in
//! the frame's submission or without a frame. A capture of an HDR output is its scene
//! encoded with the SDR plan (clipped); a capture shows the cursor only when it embeds it;
//! a submission without a frame shows the cursor the scene's tile holds.

use koke_geom::{Framebuffer, Point, Rect};
use koke_gpu::testing::{GbmUsage, GpuTestEnv, TestBuffer};
use koke_gpu::{Fourcc, HostReadback, MemoryCategory};
use koke_render::ops::{DrawOp, Premultiplied};
use koke_render::reference::{Image8, Image10, RefFrame, RefTexture};
use koke_render::{
    Backdrops, CaptureImage, EncodeDamage, EncodeDest, EncodeTarget, FrameTimes, OffscreenKind,
    Renderer, ShmFormat,
};

use super::support::{
    PLUS_MINUS_1, buffer_size, check_within, check10, one_to_one, target_image, target_image10,
    tone_mapped,
};
use super::{
    BLEND, CLEAR_8BIT, SOLID_8BIT, assert_matches, frame_size, hdr10, import_target, rect, sdr,
    wait,
};

const W: i32 = 64;
const H: i32 = 48;
/// The cursor's edge.
const C: i32 = 12;
/// Twice SDR white in red: a highlight the PQ output shows and an SDR capture clips.
const BRIGHT: Premultiplied = Premultiplied([2.0, 0.5, 0.25, 1.0]);
/// What an SDR encode makes of [`BRIGHT`].
const CLIPPED: Premultiplied = Premultiplied([1.0, 0.5, 0.25, 1.0]);

/// The scene: a clear, an opaque solid, a blended one and an HDR highlight of `bright`.
fn background<T>(bright: Premultiplied) -> Vec<DrawOp<T>> {
    let all = vec![rect(0, 0, W, H)];
    vec![
        DrawOp::Clear {
            color: CLEAR_8BIT,
            at: all.clone(),
        },
        DrawOp::Solid {
            dst: rect(0, 0, 32, 24),
            damage: all.clone(),
            color: SOLID_8BIT,
        },
        DrawOp::Solid {
            dst: rect(16, 12, 48, 36),
            damage: all.clone(),
            color: BLEND,
        },
        DrawOp::Solid {
            dst: rect(40, 4, 60, 10),
            damage: all,
            color: bright,
        },
    ]
}

/// A 12x12 opaque white cursor with a black outline.
fn cursor_image() -> Image8 {
    Image8::from_fn(C as u32, C as u32, Fourcc::ARGB8888, |x, y| {
        let last = C as u32 - 1;
        if x == 0 || y == 0 || x == last || y == last {
            [0, 0, 0, 255]
        } else {
            [255, 255, 255, 255]
        }
    })
}

/// The cursor drawn 1:1 at (`x`, `y`), and its region.
fn cursor_at<T>(tex: T, x: i32, y: i32) -> (Rect<i32, Framebuffer>, Vec<DrawOp<T>>) {
    let at = rect(x, y, x + C, y + C);
    let op = DrawOp::Texture {
        tex,
        draw: one_to_one(C, C, at),
        damage: vec![at],
        blend: true,
    };
    (at, vec![op])
}

/// The SDR picture of the scene in `format`, with the cursor at `cursor` if any.
fn expected(format: Fourcc, cursor: Option<(i32, i32)>) -> Image8 {
    let mut frame = RefFrame::new(W as u32, H as u32, format);
    for op in background(CLIPPED) {
        frame.record(op);
    }
    if let Some((x, y)) = cursor {
        let texture = RefTexture {
            image: cursor_image(),
        };
        for op in cursor_at(texture, x, y).1 {
            frame.record(op);
        }
    }
    frame.finish(&EncodeDamage::Full, None)
}

/// The pixels of a readback of the whole `W`x`H` image, once its GPU work has completed.
fn read(readback: &HostReadback, format: Fourcc) -> Image8 {
    let bytes = readback.bytes().expect("the submission completed");
    Image8 {
        width: W as u32,
        height: H as u32,
        stride: readback.stride(),
        format,
        bytes: bytes.to_vec(),
    }
}

/// The (count, bytes) of the device's CaptureBuffer images.
fn capture_images(env: &GpuTestEnv) -> (u64, u64) {
    env.device()
        .memory_report()
        .by_category
        .into_iter()
        .find(|(c, _, _)| *c == MemoryCategory::CaptureBuffer)
        .map(|(_, count, bytes)| (count, bytes))
        .expect("a capture category")
}

/// A capture of `dest`, all of it, read back if `read`, showing `cursor`.
fn capture<'a>(
    dest: EncodeDest<'a>,
    cursor: Option<koke_render::CursorDraw>,
    read: bool,
) -> EncodeTarget<'a> {
    EncodeTarget {
        dest,
        damage: EncodeDamage::Full,
        color: sdr(),
        cursor,
        readback: read.then(|| rect(0, 0, W, H)),
    }
}

fn dmabuf(env: &GpuTestEnv, format: Fourcc) -> TestBuffer {
    env.buffers().allocate_default(
        env.device(),
        W as u32,
        H as u32,
        format,
        GbmUsage::Rendering,
    )
}

/// ADR-010 decision 8: a frame of a PQ output (10-bit scanout) carries two captures in its
/// submission, one into a client's ARGB8888 dmabuf and one into the compositor's XRGB8888
/// image read back to host memory; each shows the scene with the SDR encode, so the
/// highlight is clipped to SDR white, within one code of the CPU reference. The captures'
/// encodes are timed apart from the scanout's.
#[test]
fn a_capture_of_an_hdr_output_is_its_scene_clipped_to_sdr() {
    let env = GpuTestEnv::new("a_capture_of_an_hdr_output_is_its_scene_clipped_to_sdr");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let scanout = env.buffers().allocate_default(
        env.device(),
        W as u32,
        H as u32,
        Fourcc::XRGB2101010,
        GbmUsage::Rendering,
    );
    let scanout = import_target(&renderer, &scanout);
    let client = dmabuf(&env, Fourcc::ARGB8888);
    let client_target = import_target(&renderer, &client);
    let image: CaptureImage = renderer
        .create_capture_image(frame_size(W, H), Fourcc::XRGB8888)
        .expect("a capture image");
    let (count, bytes) = capture_images(&env);
    assert_eq!(count, 1);
    assert!(
        bytes >= u64::from(image.row_bytes()) * H as u64,
        "{bytes} bytes"
    );
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();

    let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
    for op in background(BRIGHT) {
        frame.record(op);
    }
    let captures = [
        capture(EncodeDest::Target(&client_target), None, false),
        capture(EncodeDest::Image(&image), None, true),
    ];
    let encoded = frame
        .finish_with(EncodeDamage::Full, &hdr10(), &captures)
        .expect("the frame");
    wait(&encoded.fence);
    assert_eq!(encoded.readbacks.len(), 2, "one slot per capture");
    assert!(
        encoded.readbacks[0].is_none(),
        "the dmabuf is not read back"
    );
    let shm = read(
        encoded.readbacks[1].as_ref().expect("the image's readback"),
        Fourcc::XRGB8888,
    );
    let failures: Vec<String> = [
        check_within(
            &env,
            "dmabuf",
            &expected(Fourcc::ARGB8888, None),
            &target_image(&second, &client),
            PLUS_MINUS_1,
        ),
        check_within(
            &env,
            "shm",
            &expected(Fourcc::XRGB8888, None),
            &shm,
            PLUS_MINUS_1,
        ),
    ]
    .into_iter()
    .filter_map(Result::err)
    .collect();
    let highlight = shm.rgba(50, 6);
    assert_eq!(
        highlight[0], 255,
        "the highlight is clipped to SDR white: {highlight:?}"
    );
    assert_matches(failures);
    let times = super::support::poll_until(|| {
        !matches!(
            renderer.frame_times(encoded.fence.point()),
            FrameTimes::Pending
        )
    });
    assert!(times, "the frame's times came");
    if let FrameTimes::Measured(times) = renderer.frame_times(encoded.fence.point()) {
        assert!(times.capture > std::time::Duration::ZERO, "{times:?}");
    }
    drop(encoded);
    drop(captures);
    drop((image, client_target, scanout));
    drop((renderer, scene, backdrops, second));
    let gone = super::support::poll_until(|| {
        env.device().maintain().expect("the device lives");
        capture_images(&env).0 == 0
    });
    assert!(gone, "the image is destroyed once retired");
    env.finish();
}

/// ADR-010 decision 7: in a frame that draws the cursor, a capture given the frame's cursor
/// shows it and one given none does not (a capture whose cursor goes as metadata); a
/// submission without a frame shows the cursor the scene's tile holds, or none. The
/// frames that follow draw the cursor elsewhere, encoding only its regions, and the tile
/// follows.
#[test]
fn a_capture_shows_the_cursor_only_when_it_embeds_it() {
    let env = GpuTestEnv::new("a_capture_shows_the_cursor_only_when_it_embeds_it");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let format = Fourcc::ARGB8888;
    let cursor = cursor_image();
    let texture = renderer
        .compositor_texture(
            ShmFormat::Argb8888,
            buffer_size(C, C),
            cursor.stride,
            &cursor.bytes,
        )
        .expect("the cursor's texture");
    let scanout = dmabuf(&env, Fourcc::XRGB8888);
    let scanout = import_target(&renderer, &scanout);
    let embedded = renderer
        .create_capture_image(frame_size(W, H), format)
        .expect("an image");
    let hidden = renderer
        .create_capture_image(frame_size(W, H), format)
        .expect("an image");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut failures = Vec::new();
    let mut check = |name: &str, actual: Image8, cursor: Option<(i32, i32)>| {
        failures.extend(
            check_within(&env, name, &expected(format, cursor), &actual, PLUS_MINUS_1).err(),
        );
    };

    let first = (10, 8);
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
    for op in background(CLIPPED) {
        frame.record(op);
    }
    let (region, ops) = cursor_at(texture.clone(), first.0, first.1);
    frame.draw_cursor(region, ops);
    let draw = frame.cursor().expect("the frame draws its cursor");
    assert_eq!(draw.region(), region);
    let captures = [
        capture(EncodeDest::Image(&embedded), Some(draw), true),
        capture(EncodeDest::Image(&hidden), None, true),
    ];
    let encoded = frame
        .finish_with(EncodeDamage::Full, &sdr(), &captures)
        .expect("the frame");
    wait(&encoded.fence);
    check(
        "embedded",
        read(encoded.readbacks[0].as_ref().unwrap(), format),
        Some(first),
    );
    check(
        "hidden",
        read(encoded.readbacks[1].as_ref().unwrap(), format),
        None,
    );
    drop(encoded);
    assert_eq!(
        scene.cursor(),
        Some(draw),
        "the tile holds the frame's cursor"
    );

    // The cursor moves: the frame redraws and encodes the old and new regions only.
    let second = (40, 30);
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
    let old = region;
    let (region, ops) = cursor_at(texture.clone(), second.0, second.1);
    for op in background(CLIPPED) {
        let damage = vec![old, region];
        frame.record(match op {
            DrawOp::Clear { color, .. } => DrawOp::Clear { color, at: damage },
            DrawOp::Solid { dst, color, .. } => DrawOp::Solid { dst, color, damage },
            other => other,
        });
    }
    frame.draw_cursor(region, ops);
    wait(
        &frame
            .finish(EncodeDamage::Partial(vec![old, region]), &sdr())
            .expect("the frame"),
    );
    let held = scene.cursor().expect("the tile holds the moved cursor");
    assert_eq!(held.region(), region);

    let without = [
        capture(EncodeDest::Image(&embedded), Some(held), true),
        capture(EncodeDest::Image(&hidden), None, true),
    ];
    let encoded = renderer
        .encode_scene(&mut scene, &without)
        .expect("a capture without a frame");
    wait(&encoded.fence);
    check(
        "without a frame, embedded",
        read(encoded.readbacks[0].as_ref().unwrap(), format),
        Some(second),
    );
    check(
        "without a frame, hidden",
        read(encoded.readbacks[1].as_ref().unwrap(), format),
        None,
    );
    drop(encoded);

    // A cursor taken before it moved shows none rather than a stale one.
    let stale = [capture(EncodeDest::Image(&embedded), Some(draw), true)];
    let encoded = renderer
        .encode_scene(&mut scene, &stale)
        .expect("a capture");
    wait(&encoded.fence);
    check(
        "a stale cursor",
        read(encoded.readbacks[0].as_ref().unwrap(), format),
        None,
    );
    assert_matches(failures);
    drop(encoded);
    drop((texture, embedded, hidden, scanout));
    drop((renderer, scene, backdrops));
    env.finish();
}

/// A capture whose target is not the scene's size is refused before anything is recorded.
#[test]
fn a_capture_of_another_size_is_refused() {
    let env = GpuTestEnv::new("a_capture_of_another_size_is_refused");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let image = renderer
        .create_capture_image(frame_size(W / 2, H), Fourcc::XRGB8888)
        .expect("an image");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let refused = renderer.encode_scene(
        &mut scene,
        &[capture(EncodeDest::Image(&image), None, true)],
    );
    assert!(refused.is_err(), "{refused:?}");
    drop((image, renderer, scene));
    env.finish();
}

/// The part of the scene a later offscreen frame changes: the highlight's.
fn changed() -> Rect<i32, Framebuffer> {
    rect(40, 4, 60, 10)
}

/// A later frame's change: an opaque cyan over [`changed`], which no SDR encode makes the
/// same as what the scene showed there.
fn change<T>() -> DrawOp<T> {
    DrawOp::Solid {
        dst: changed(),
        damage: vec![changed()],
        color: Premultiplied([0.0, 0.75, 1.0, 1.0]),
    }
}

/// ADR-010 decision 5 (m3-plan C3): a window's capture draws on an offscreen scene of its
/// own, which no output shows. A frame of that scene encodes into its captures only: the
/// scene is drawn and each capture shows it, within one code of the CPU reference; a later
/// frame draws what changed and its capture shows the scene as a whole.
#[test]
fn an_offscreen_frame_encodes_into_its_captures_only() {
    let env = GpuTestEnv::new("an_offscreen_frame_encodes_into_its_captures_only");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let format = Fourcc::ARGB8888;
    let client = dmabuf(&env, format);
    let client_target = import_target(&renderer, &client);
    let image = renderer
        .create_capture_image(frame_size(W, H), Fourcc::XRGB8888)
        .expect("a capture image");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();

    let mut frame = renderer.offscreen_frame(&mut scene, &mut backdrops);
    for op in background(CLIPPED) {
        frame.record(op);
    }
    let captures = [
        capture(EncodeDest::Target(&client_target), None, false),
        capture(EncodeDest::Image(&image), None, true),
    ];
    let encoded = frame
        .finish_with(EncodeDamage::Full, &sdr(), &captures)
        .expect("the offscreen frame");
    wait(&encoded.fence);
    assert_eq!(encoded.readbacks.len(), 2, "one slot per capture");
    let mut failures: Vec<String> = [
        check_within(
            &env,
            "dmabuf",
            &expected(format, None),
            &target_image(&second, &client),
            PLUS_MINUS_1,
        ),
        check_within(
            &env,
            "shm",
            &expected(Fourcc::XRGB8888, None),
            &read(encoded.readbacks[1].as_ref().unwrap(), Fourcc::XRGB8888),
            PLUS_MINUS_1,
        ),
    ]
    .into_iter()
    .filter_map(Result::err)
    .collect();
    drop(encoded);

    // A later frame draws only what changed; a capture of the changed part shows the scene:
    // the change where it was drawn, the first frame's pixels elsewhere (CP-M3-2 F1-06: the
    // change shows apart from what was there, even after the SDR encode).
    let mut after = RefFrame::new(W as u32, H as u32, Fourcc::XRGB8888);
    for op in background(CLIPPED).into_iter().chain([change()]) {
        after.record(op);
    }
    let after = after.finish(&EncodeDamage::Full, None);
    assert_ne!(
        after.bytes,
        expected(Fourcc::XRGB8888, None).bytes,
        "the change shows"
    );
    let mut frame = renderer.offscreen_frame(&mut scene, &mut backdrops);
    frame.record(change());
    let changed = [EncodeTarget {
        damage: EncodeDamage::Partial(vec![changed()]),
        ..capture(EncodeDest::Image(&image), None, true)
    }];
    let encoded = frame
        .finish_with(EncodeDamage::Partial(Vec::new()), &sdr(), &changed)
        .expect("the second offscreen frame");
    wait(&encoded.fence);
    failures.extend(
        check_within(
            &env,
            "shm after a change",
            &after,
            &read(encoded.readbacks[0].as_ref().unwrap(), Fourcc::XRGB8888),
            PLUS_MINUS_1,
        )
        .err(),
    );
    assert_matches(failures);
    drop(encoded);
    drop(changed);
    drop(captures);
    drop((image, client_target));
    drop((renderer, scene, backdrops, second));
    env.finish();
}

/// CP-M3-1b's E1-02: a capture into a buffer object that the frame also samples (a client
/// that captures into the buffer its window shows) is refused alone: the frame and its
/// other captures are drawn, and the refused capture writes nothing and asks for no
/// readback. Without a frame, a second capture into the buffer object of the first is
/// refused the same way.
#[test]
fn a_capture_that_aliases_what_the_frame_samples_is_refused_alone() {
    let env = GpuTestEnv::new("a_capture_that_aliases_what_the_frame_samples_is_refused_alone");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let format = Fourcc::ARGB8888;
    let scanout = dmabuf(&env, Fourcc::XRGB8888);
    let scanout_target = import_target(&renderer, &scanout);
    let shown = dmabuf(&env, format);
    let texture = super::support::with_desc(&shown, |d| renderer.import_awaited_texture(d))
        .expect("the window's texture");
    let aliasing = import_target(&renderer, &shown);
    let again = import_target(&renderer, &shown);
    let image = renderer
        .create_capture_image(frame_size(W, H), format)
        .expect("an image");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();

    let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout_target);
    for op in background(CLIPPED) {
        frame.record(op);
    }
    frame.record(DrawOp::Texture {
        tex: texture.clone(),
        draw: one_to_one(8, 8, rect(0, 0, 8, 8)),
        damage: vec![rect(0, 0, 8, 8)],
        blend: false,
    });
    let captures = [
        capture(EncodeDest::Target(&aliasing), None, false),
        capture(EncodeDest::Image(&image), None, true),
    ];
    let encoded = frame
        .finish_with(EncodeDamage::Full, &sdr(), &captures)
        .expect("the frame is drawn");
    wait(&encoded.fence);
    assert_eq!(encoded.refused, [true, false], "the aliasing capture alone");
    assert!(encoded.readbacks[0].is_none());
    let mut failures: Vec<String> = Vec::new();
    let mut expected_frame = RefFrame::new(W as u32, H as u32, format);
    for op in background(CLIPPED) {
        expected_frame.record(op);
    }
    let window = RefTexture {
        image: target_image(&second, &shown),
    };
    expected_frame.record(DrawOp::Texture {
        tex: window,
        draw: one_to_one(8, 8, rect(0, 0, 8, 8)),
        damage: vec![rect(0, 0, 8, 8)],
        blend: false,
    });
    let expected_image = expected_frame.finish(&EncodeDamage::Full, None);
    failures.extend(
        check_within(
            &env,
            "the other capture",
            &expected_image,
            &read(encoded.readbacks[1].as_ref().unwrap(), format),
            PLUS_MINUS_1,
        )
        .err(),
    );
    drop(encoded);

    let both = [
        capture(EncodeDest::Target(&aliasing), None, false),
        capture(EncodeDest::Target(&again), None, false),
        capture(EncodeDest::Image(&image), None, true),
    ];
    let encoded = renderer
        .encode_scene(&mut scene, &both)
        .expect("the captures without a frame");
    wait(&encoded.fence);
    assert_eq!(encoded.refused, [false, true, false], "the second write");
    failures.extend(
        check_within(
            &env,
            "the first capture without a frame",
            &expected_image,
            &target_image(&second, &shown),
            PLUS_MINUS_1,
        )
        .err(),
    );
    assert_matches(failures);
    drop(encoded);
    drop((both, captures));
    drop((texture, aliasing, again, image, scanout_target));
    drop((renderer, scene, backdrops, second));
    env.finish();
}

/// CP-M3-1b's E1-03: a frame that changes the scene away from the cursor does not draw it
/// (Smithay skips an element without damage), but still shows it there
/// ([`FrameRecorder::show_cursor`]): a capture riding that frame shows the cursor, and so
/// does a capture without a frame after it. Once a frame shows no cursor, none shows (no
/// stale cursor).
#[test]
fn a_frame_that_does_not_draw_the_cursor_keeps_showing_it() {
    let env = GpuTestEnv::new("a_frame_that_does_not_draw_the_cursor_keeps_showing_it");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let format = Fourcc::ARGB8888;
    let cursor = cursor_image();
    let texture = renderer
        .compositor_texture(
            ShmFormat::Argb8888,
            buffer_size(C, C),
            cursor.stride,
            &cursor.bytes,
        )
        .expect("the cursor's texture");
    let scanout = dmabuf(&env, Fourcc::XRGB8888);
    let scanout = import_target(&renderer, &scanout);
    let embedded = renderer
        .create_capture_image(frame_size(W, H), format)
        .expect("an image");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut failures = Vec::new();
    let mut check = |name: &str, actual: Image8, cursor: Option<(i32, i32)>| {
        failures.extend(
            check_within(&env, name, &expected(format, cursor), &actual, PLUS_MINUS_1).err(),
        );
    };

    let at = (10, 8);
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
    for op in background(CLIPPED) {
        frame.record(op);
    }
    let (region, ops) = cursor_at(texture.clone(), at.0, at.1);
    frame.draw_cursor(region, ops);
    wait(
        &frame
            .finish(EncodeDamage::Full, &sdr())
            .expect("the first frame"),
    );

    // The bright solid is drawn again, away from the cursor; the cursor is not drawn.
    let away = rect(40, 4, 60, 10);
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
    frame.record(DrawOp::Solid {
        dst: away,
        damage: vec![away],
        color: BRIGHT,
    });
    frame.show_cursor(region);
    let shown = frame
        .cursor()
        .expect("the frame shows the cursor it does not draw");
    assert_eq!(shown.region(), region);
    let captures = [capture(EncodeDest::Image(&embedded), Some(shown), true)];
    let encoded = frame
        .finish_with(EncodeDamage::Partial(vec![away]), &sdr(), &captures)
        .expect("the frame");
    wait(&encoded.fence);
    check(
        "riding a frame that does not draw the cursor",
        read(encoded.readbacks[0].as_ref().unwrap(), format),
        Some(at),
    );
    drop(encoded);
    let held = scene.cursor().expect("the tile still holds the cursor");
    assert_eq!(held.region(), region);
    let without = [capture(EncodeDest::Image(&embedded), Some(held), true)];
    let encoded = renderer
        .encode_scene(&mut scene, &without)
        .expect("a capture without a frame");
    wait(&encoded.fence);
    check(
        "without a frame after it",
        read(encoded.readbacks[0].as_ref().unwrap(), format),
        Some(at),
    );
    drop(encoded);

    // The cursor is hidden: the frame redraws its region and shows none.
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
    for op in background(CLIPPED) {
        frame.record(match op {
            DrawOp::Clear { color, .. } => DrawOp::Clear {
                color,
                at: vec![region],
            },
            DrawOp::Solid { dst, color, .. } => DrawOp::Solid {
                dst,
                color,
                damage: vec![region],
            },
            other => other,
        });
    }
    assert!(frame.cursor().is_none(), "the frame shows no cursor");
    wait(
        &frame
            .finish(EncodeDamage::Partial(vec![region]), &sdr())
            .expect("the frame"),
    );
    assert!(scene.cursor().is_none(), "no stale cursor");
    let stale = [capture(EncodeDest::Image(&embedded), Some(held), true)];
    let encoded = renderer
        .encode_scene(&mut scene, &stale)
        .expect("a capture");
    wait(&encoded.fence);
    check(
        "after the cursor was hidden",
        read(encoded.readbacks[0].as_ref().unwrap(), format),
        None,
    );
    assert_matches(failures);
    drop(encoded);
    drop((texture, embedded, scanout));
    drop((renderer, scene, backdrops));
    env.finish();
}

/// A color outside BT.709 (scRGB's negative channels), exact in FP16.
const WIDE_GREEN: Premultiplied = Premultiplied([-0.375, 0.75, -0.125, 1.0]);
/// A gray highlight of 1.5 (2.4 times SDR white's light), which the tone-mapped capture
/// compresses to the code 252.
const GRAY_HIGHLIGHT: Premultiplied = Premultiplied([1.5, 1.5, 1.5, 1.0]);

/// The scene of an HDR output for its tone-mapped capture: the background with [`BRIGHT`],
/// a [`WIDE_GREEN`] solid and a [`GRAY_HIGHLIGHT`] one.
fn hdr_scene<T>() -> Vec<DrawOp<T>> {
    let mut ops = background(BRIGHT);
    for (dst, color) in [
        (rect(50, 30, 62, 46), WIDE_GREEN),
        (rect(2, 30, 14, 46), GRAY_HIGHLIGHT),
    ] {
        ops.push(DrawOp::Solid {
            dst,
            damage: vec![rect(0, 0, W, H)],
            color,
        });
    }
    ops
}

/// The reference of [`hdr_scene`] in `format`, with the cursor at `cursor` if any.
fn hdr_reference(format: Fourcc, cursor: Option<(i32, i32)>) -> RefFrame {
    let mut frame = RefFrame::new(W as u32, H as u32, format);
    for op in hdr_scene() {
        frame.record(op);
    }
    if let Some((x, y)) = cursor {
        let texture = RefTexture {
            image: cursor_image(),
        };
        for op in cursor_at(texture, x, y).1 {
            frame.record(op);
        }
    }
    frame
}

/// D2 (ADR-029 decision 25, m5b-plan 4.11): a frame of a PQ output carries captures encoded
/// with the tone-mapped capture's plan, one into a client's ARGB8888 dmabuf showing the
/// frame's cursor (the cursor tile's encode) and one into the compositor's XRGB8888 image;
/// then a capture without a frame shows the cursor the tile holds, and a window's layer is
/// encoded from a texel. Each is within one code of the reference: the highlight is
/// compressed below SDR white instead of clipped, the color outside BT.709 is mapped, and
/// the cursor's white is 243. The output's own PQ encode in the same submission stays
/// within one 10-bit code of its reference.
#[test]
fn a_tone_mapped_capture_compresses_an_hdr_outputs_highlights() {
    let env = GpuTestEnv::new("a_tone_mapped_capture_compresses_an_hdr_outputs_highlights");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let plan = tone_mapped();
    let cursor = cursor_image();
    let texture = renderer
        .compositor_texture(
            ShmFormat::Argb8888,
            buffer_size(C, C),
            cursor.stride,
            &cursor.bytes,
        )
        .expect("the cursor's texture");
    let scanout_buffer = env.buffers().allocate_default(
        env.device(),
        W as u32,
        H as u32,
        Fourcc::XRGB2101010,
        GbmUsage::Rendering,
    );
    let scanout = import_target(&renderer, &scanout_buffer);
    let stream = renderer
        .create_capture_image(frame_size(W, H), Fourcc::XRGB2101010)
        .expect("a PQ stream image");
    let client = dmabuf(&env, Fourcc::ARGB8888);
    let client_target = import_target(&renderer, &client);
    let image = renderer
        .create_capture_image(frame_size(W, H), Fourcc::XRGB8888)
        .expect("a capture image");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut failures = Vec::new();

    let at = (10, 8);
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
    for op in hdr_scene() {
        frame.record(op);
    }
    let (region, ops) = cursor_at(texture.clone(), at.0, at.1);
    frame.draw_cursor(region, ops);
    let draw = frame.cursor().expect("the frame draws its cursor");
    let captures = [
        EncodeTarget {
            color: plan,
            ..capture(EncodeDest::Target(&client_target), Some(draw), false)
        },
        EncodeTarget {
            color: plan,
            ..capture(EncodeDest::Image(&image), None, true)
        },
        EncodeTarget {
            color: hdr10(),
            ..capture(EncodeDest::Image(&stream), Some(draw), true)
        },
    ];
    let encoded = frame
        .finish_with(EncodeDamage::Full, &hdr10(), &captures)
        .expect("the frame");
    wait(&encoded.fence);
    let tone_mapped_reference = |format, cursor| {
        hdr_reference(format, cursor).finish_8bit(&plan, &EncodeDamage::Full, None)
    };
    let shown = target_image(&second, &client);
    failures.extend(
        check_within(
            &env,
            "dmabuf",
            &tone_mapped_reference(Fourcc::ARGB8888, Some(at)),
            &shown,
            PLUS_MINUS_1,
        )
        .err(),
    );
    let shm = read(
        encoded.readbacks[1].as_ref().expect("the image's readback"),
        Fourcc::XRGB8888,
    );
    failures.extend(
        check_within(
            &env,
            "shm",
            &tone_mapped_reference(Fourcc::XRGB8888, None),
            &shm,
            PLUS_MINUS_1,
        )
        .err(),
    );
    let scanout_reference = hdr_reference(Fourcc::XRGB2101010, Some(at)).finish_10bit(
        &hdr10(),
        &EncodeDamage::Full,
        None,
    );
    let readback = encoded.readbacks[2].as_ref().expect("a PQ readback");
    let streamed = Image10 {
        width: W as u32,
        height: H as u32,
        stride: readback.stride(),
        format: Fourcc::XRGB2101010,
        bytes: readback.bytes().expect("completed").to_vec(),
    };
    failures.extend(
        check10(&env, "PQ stream", &scanout_reference, &streamed, |_, _| {
            String::new()
        })
        .err(),
    );
    failures.extend(
        check10(
            &env,
            "scanout",
            &scanout_reference,
            &target_image10(&second, &scanout_buffer),
            |_, _| String::new(),
        )
        .err(),
    );
    assert_eq!(
        shm.rgba(8, 40),
        [252, 252, 252, 255],
        "the gray highlight is compressed, not clipped"
    );
    let red = shm.rgba(50, 6);
    assert!(
        red[2] > 64 + 1,
        "the saturated highlight is desaturated toward its luminance, not clipped: {red:?}"
    );
    let white = shown.rgba(at.0 as u32 + C as u32 / 2, at.1 as u32 + C as u32 / 2);
    assert_eq!(white, [243, 243, 243, 255], "the cursor's white");
    drop(encoded);

    let held = scene.cursor().expect("the tile holds the cursor");
    let without = [EncodeTarget {
        color: plan,
        ..capture(EncodeDest::Image(&image), Some(held), true)
    }];
    let encoded = renderer
        .encode_scene(&mut scene, &without)
        .expect("a capture without a frame");
    wait(&encoded.fence);
    failures.extend(
        check_within(
            &env,
            "without a frame",
            &tone_mapped_reference(Fourcc::XRGB8888, Some(at)),
            &read(encoded.readbacks[0].as_ref().unwrap(), Fourcc::XRGB8888),
            PLUS_MINUS_1,
        )
        .err(),
    );
    drop(encoded);

    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W, H))
        .expect("a layer");
    renderer
        .draw_layer(&layer, hdr_scene())
        .expect("the layer's draw");
    let (cw, ch, from) = (32, 24, (30, 20));
    let window = renderer
        .create_capture_image(frame_size(cw, ch), Fourcc::ARGB8888)
        .expect("a capture image");
    let window_capture = EncodeTarget {
        dest: EncodeDest::Image(&window),
        damage: EncodeDamage::Full,
        color: plan,
        cursor: None,
        readback: Some(rect(0, 0, cw, ch)),
    };
    let encoded = renderer
        .encode_offscreen(&layer, Point::new(from.0, from.1), &[window_capture])
        .expect("the layer's encode");
    wait(&encoded.fence);
    let readback = encoded.readbacks[0].as_ref().expect("its readback");
    let got = Image8 {
        width: cw as u32,
        height: ch as u32,
        stride: readback.stride(),
        format: Fourcc::ARGB8888,
        bytes: readback.bytes().expect("completed").to_vec(),
    };
    let whole = tone_mapped_reference(Fourcc::ARGB8888, None);
    let want = Image8::from_fn(cw as u32, ch as u32, Fourcc::ARGB8888, |x, y| {
        whole.rgba(x + from.0 as u32, y + from.1 as u32)
    });
    failures.extend(check_within(&env, "a window's layer", &want, &got, PLUS_MINUS_1).err());
    assert_matches(failures);
    drop(encoded);
    drop((
        window,
        layer,
        texture,
        image,
        stream,
        client_target,
        scanout,
    ));
    drop((renderer, scene, backdrops, second));
    env.finish();
}
