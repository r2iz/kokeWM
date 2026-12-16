// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 on the GPU (feature `gpu-tests`; run through `scripts/check-gpu.sh`): m5b-plan 4.2's
//! invalidation table where the renderer keeps what it drew. A window's raw layer shows
//! its surfaces' colors: a new color of one (also by a commit without a buffer, and a
//! synchronized subsurface's with its parent's commit) is a new layer, drawn again whole,
//! while a commit that keeps the colors keeps the layer. A new drawing epoch of an output
//! leaves its scene unknown, so that no capture-only encode answers from the old color and
//! the next frame draws it whole (ADR-029 decision 39).
//!
//! L3 (m5b-plan W1): a color-managed window is drawn as the CPU reference decodes it, adapts
//! it to the output's drawing color and encodes it; a new color leaves no pixel of the old
//! one; a curved window of two surfaces is adapted once, after their composite (D-2).
//!
//! m5b-plan Q5's wiring (4.2 steps 3 and 5, ADR-029 decisions 21 and 29): a window whose
//! buffer is an NV12 or P010 dmabuf (filled by the device with known codes) is drawn through
//! `DrawOp::TextureYuv` with its surface's representation, against the CPU reference, and a
//! commit of the representation alone draws it again in the new one.

use koke_color::{AdaptTarget, EncodePlan, OutputAdapt, OutputColor, SurfaceDecode};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use wayland_client::protocol::wl_shm;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use crate::app::color::surface_color_plan;
use crate::testkit::client::{
    ClientColorManager, ClientImageDescription, PATTERN_OFFSET, PATTERN_POOL_LEN, PATTERN_STRIDE,
    ParamsRequest, ShmContents, TestClient, pattern_byte,
};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::vk_smithay::layer_store::LayerRevision;

const PERCEPTUAL: u32 = 0;

/// A ready description of `tf` on `primaries`.
fn described(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    manager: ClientColorManager,
    tf: TransferFunction,
    primaries: Primaries,
) -> ClientImageDescription {
    let creator = client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(tf.into()),
        ParamsRequest::PrimariesNamed(primaries.into()),
    ] {
        client.params(creator, request).expect("a request");
    }
    let description = client.create_from_params(creator).expect("a create");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    description
}

/// The fixture's only window.
fn the_window(gpu: &mut GpuFixture) -> Window {
    let windows = gpu.fixture().state().windows();
    let (_, record) = windows.iter().next().expect("one window");
    record.window().clone()
}

fn content(revision: Option<LayerRevision>) -> u64 {
    revision.expect("the window shows").content
}

/// m5b-plan 4.2 (a color change within a layer): the layer's contents go on with the colors
/// of its surfaces, the toplevel's (a commit of the description alone, no buffer) and a
/// synchronized subsurface's (with the parent's commit), and stay with a commit that keeps
/// them.
#[test]
fn a_new_color_of_a_windows_surface_is_a_new_layer() {
    let mut gpu = GpuFixture::new("color-layer-revision");
    let mut client = gpu.fixture().connect().expect("a client");
    let manager = client.bind_color_manager(2).expect("a manager");
    let toplevel = gpu.fixture().map_toplevel(&mut client).expect("a toplevel");
    let subsurface = client
        .create_subsurface(toplevel, (4, 4))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("a buffer");
    client.commit(toplevel).expect("the parent takes it");
    client.set_subsurface_sync(subsurface, true).expect("sync");
    let color = client
        .get_color_surface(manager, toplevel)
        .expect("a color object");
    let sub_color = client
        .get_color_surface(manager, subsurface)
        .expect("a color object");
    client.commit(toplevel).expect("a commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let pq = described(
        &mut gpu,
        &mut client,
        manager,
        TransferFunction::St2084Pq,
        Primaries::Bt2020,
    );
    let window = the_window(&mut gpu);
    let first = content(gpu.window_layer_revision(&window));

    client
        .commit(toplevel)
        .expect("a commit that changes nothing");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        content(gpu.window_layer_revision(&window)),
        first,
        "the same colors"
    );

    client
        .set_surface_description(color, pq, PERCEPTUAL)
        .expect("a set");
    client.commit(toplevel).expect("the description alone");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let toplevel_changed = content(gpu.window_layer_revision(&window));
    assert!(toplevel_changed > first, "the toplevel's new color");

    client
        .set_surface_description(sub_color, pq, PERCEPTUAL)
        .expect("a set");
    client.commit_surface(subsurface).expect("its own commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        content(gpu.window_layer_revision(&window)),
        toplevel_changed,
        "held for the parent's commit"
    );
    client.commit(toplevel).expect("the parent's commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(
        content(gpu.window_layer_revision(&window)) > toplevel_changed,
        "the subsurface's new color"
    );

    drop(client);
    gpu.settle();
    gpu.finish();
}

/// m5b-plan 4.2's regression of a capture-only submit (ADR-010's resend without a frame): a
/// new drawing epoch, even of the same encode, leaves the output's scene unknown, so that no
/// capture answers from the scene drawn in the old color; the next frame draws it whole and
/// it is known again.
#[test]
fn a_new_drawing_epoch_leaves_the_scene_unknown_until_a_frame_draws_it_whole() {
    let mut gpu = GpuFixture::new("color-epoch-scene");
    let mut client = gpu.fixture().connect().expect("a client");
    gpu.fixture().map_toplevel(&mut client).expect("a toplevel");
    assert!(gpu.present(), "the first frame");
    gpu.release_host_buffers();
    gpu.settle();
    assert!(gpu.scene_known());

    gpu.next_output_color(&OutputColor::Sdr);

    assert!(!gpu.scene_known(), "the old color's scene");
    assert!(gpu.present(), "a frame, though nothing else changed");
    assert!(gpu.scene_known());
    drop(client);
    gpu.release_host_buffers();
    gpu.settle();
    gpu.finish();
}

/// The pool of a pattern buffer (`ShmContents::Pattern`, `ShmContents::PatternIn`).
fn pattern_pool() -> Vec<u8> {
    let len = usize::try_from(PATTERN_POOL_LEN).expect("a positive length");
    (0..len).map(pattern_byte).collect()
}

/// The premultiplied sample of texel (`x`, `y`) of a 64x48 pattern buffer in `pool`, read as
/// a UNORM view reads it: B, G, R, A in memory; opaque if `opaque` (XRGB8888).
fn pattern_sample(pool: &[u8], x: u32, y: u32, opaque: bool) -> [f64; 4] {
    let at = usize::try_from(PATTERN_OFFSET).expect("an offset")
        + y as usize * usize::try_from(PATTERN_STRIDE).expect("a stride")
        + 4 * x as usize;
    let unorm = |b: u8| f64::from(b) / 255.0;
    let a = if opaque { 1.0 } else { unorm(pool[at + 3]) };
    [unorm(pool[at + 2]), unorm(pool[at + 1]), unorm(pool[at]), a]
}

/// Premultiplied `src` over `dst`.
fn over(src: [f64; 4], dst: [f64; 4]) -> [f64; 4] {
    std::array::from_fn(|i| src[i] + dst[i] * (1.0 - src[3]))
}

/// The 8-bit code values `encode` gives the blend-space `rgba` over the opaque black clear.
fn encoded(encode: &EncodePlan, rgba: [f64; 4]) -> [u8; 3] {
    let [r, g, b, _] = over(rgba, [0.0, 0.0, 0.0, 1.0]);
    encode.apply([r, g, b]).map(|c| (c * 255.0).round() as u8)
}

/// The pixels of `image` in the 64x48 corner (the window's) that differ from `expected` by
/// more than `tolerance` codes, and the largest difference.
fn mismatches(
    image: &koke_render::reference::Image8,
    expected: impl Fn(u32, u32) -> [u8; 3],
    tolerance: u8,
) -> (usize, u8) {
    let (mut count, mut worst) = (0, 0);
    for y in 0..48 {
        for x in 0..64 {
            let [r, g, b, _] = image.rgba(x, y);
            let want = expected(x, y);
            let d = [r, g, b]
                .iter()
                .zip(want)
                .map(|(got, want)| got.abs_diff(want))
                .max()
                .unwrap_or(0);
            worst = worst.max(d);
            if d > tolerance {
                count += 1;
            }
        }
    }
    (count, worst)
}

/// The decode of `surface`'s plan.
fn decode_of(surface: &WlSurface) -> SurfaceDecode {
    surface_color_plan(surface)
        .and_then(|plan| plan.decode)
        .expect("a decode")
}

/// The toplevel surface of the fixture's only window.
fn the_surface(gpu: &mut GpuFixture) -> WlSurface {
    the_window(gpu)
        .toplevel()
        .expect("a toplevel")
        .wl_surface()
        .clone()
}

/// L3 (m5b-plan W1; ADR-029 decisions 9, 10, 22): a PQ window of an 8-bit pattern is drawn as
/// the CPU reference decodes it, curves it to SDR white and encodes it, within a code; the
/// same pattern untagged draws its codes as they are. (The fixture's host buffers are 8-bit,
/// which no PQ encode takes: HDR10's targets are the L2's and koke-render's L3.)
#[test]
fn a_pq_window_is_drawn_as_the_reference_decodes_and_adapts_it() {
    let mut gpu = GpuFixture::new("color-pq-window");
    let mut client = gpu.fixture().connect().expect("a client");
    let manager = client.bind_color_manager(2).expect("a manager");
    let toplevel = gpu
        .fixture()
        .map_toplevel_with(
            &mut client,
            ShmContents::PatternIn(wl_shm::Format::Xrgb8888),
            |_, _| Ok(()),
        )
        .expect("a toplevel");
    let pool = pattern_pool();
    assert!(gpu.present(), "the untagged frame");
    let untagged = gpu.read_output();
    let sdr = OutputColor::Sdr.encode_plan();
    let (count, worst) = mismatches(
        &untagged,
        |x, y| encoded(&sdr, pattern_sample(&pool, x, y, true)),
        0,
    );
    assert_eq!(count, 0, "untagged: its codes as they are (worst {worst})");

    let color = client
        .get_color_surface(manager, toplevel)
        .expect("a color object");
    let pq = described(
        &mut gpu,
        &mut client,
        manager,
        TransferFunction::St2084Pq,
        Primaries::Bt2020,
    );
    client
        .set_surface_description(color, pq, PERCEPTUAL)
        .expect("a set");
    client.commit(toplevel).expect("the description alone");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let surface = the_surface(&mut gpu);
    let decode = decode_of(&surface);

    let adapt = OutputAdapt::for_window(AdaptTarget::sdr(), [&decode]);
    assert!(gpu.present(), "a frame in color");
    let image = gpu.read_output();
    let (count, worst) = mismatches(
        &image,
        |x, y| {
            encoded(
                &sdr,
                adapt.apply(decode.apply(pattern_sample(&pool, x, y, true))),
            )
        },
        1,
    );
    assert_eq!(count, 0, "worst {worst}");

    drop(client);
    gpu.release_host_buffers();
    gpu.settle();
    gpu.finish();
}

/// L3 (m5b-plan 4.2's regression: no old color's pixel stays in the persistent scene): a
/// commit of a new description alone (no buffer, so no damage) draws the whole window in the
/// new decode, each time (PQ, gamma22 on BT.2020, PQ again).
#[test]
fn a_new_color_leaves_no_pixel_of_the_old_one() {
    let mut gpu = GpuFixture::new("color-stale");
    let mut client = gpu.fixture().connect().expect("a client");
    let manager = client.bind_color_manager(2).expect("a manager");
    let toplevel = gpu
        .fixture()
        .map_toplevel_with(
            &mut client,
            ShmContents::PatternIn(wl_shm::Format::Xrgb8888),
            |_, _| Ok(()),
        )
        .expect("a toplevel");
    let pool = pattern_pool();
    let color = client
        .get_color_surface(manager, toplevel)
        .expect("a color object");
    let pq = described(
        &mut gpu,
        &mut client,
        manager,
        TransferFunction::St2084Pq,
        Primaries::Bt2020,
    );
    let wide = described(
        &mut gpu,
        &mut client,
        manager,
        TransferFunction::Gamma22,
        Primaries::Bt2020,
    );
    let surface = the_surface(&mut gpu);
    let sdr = OutputColor::Sdr.encode_plan();
    let expect_in = |decode: SurfaceDecode| {
        let adapt = OutputAdapt::for_window(AdaptTarget::sdr(), [&decode]);
        let pool = pool.clone();
        move |x, y| {
            encoded(
                &sdr,
                adapt.apply(decode.apply(pattern_sample(&pool, x, y, true))),
            )
        }
    };

    for (name, description) in [("PQ", pq), ("gamma22 on BT.2020", wide), ("PQ again", pq)] {
        client
            .set_surface_description(color, description, PERCEPTUAL)
            .expect("a set");
        client.commit(toplevel).expect("the description alone");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        assert!(gpu.present(), "{name}: a frame");
        let image = gpu.read_output();
        let (count, worst) = mismatches(&image, expect_in(decode_of(&surface)), 1);
        assert_eq!(
            count, 0,
            "{name}: no pixel of the old color (worst {worst})"
        );
        gpu.settle();
    }

    drop(client);
    gpu.release_host_buffers();
    gpu.settle();
    gpu.finish();
}

/// L3 (CP-M5b-0's D-2, J-2353): a PQ window with an untagged translucent subsurface over it
/// (an OSD) is curved once, after the two are composited in its raw layer: the output is the
/// reference's `adapt(osd over video)`, not `adapt(osd) over adapt(video)` (which the test
/// checks differs).
#[test]
fn a_curved_window_of_two_surfaces_is_adapted_after_their_composite() {
    let mut gpu = GpuFixture::new("color-after-composite");
    let mut client = gpu.fixture().connect().expect("a client");
    let manager = client.bind_color_manager(2).expect("a manager");
    let toplevel = gpu
        .fixture()
        .map_toplevel_with(
            &mut client,
            ShmContents::PatternIn(wl_shm::Format::Xrgb8888),
            |_, _| Ok(()),
        )
        .expect("a toplevel");
    let subsurface = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Pattern)
        .expect("a translucent buffer");
    let color = client
        .get_color_surface(manager, toplevel)
        .expect("a color object");
    let pq = described(
        &mut gpu,
        &mut client,
        manager,
        TransferFunction::St2084Pq,
        Primaries::Bt2020,
    );
    client
        .set_surface_description(color, pq, PERCEPTUAL)
        .expect("a set");
    client.commit(toplevel).expect("the parent's commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let surface = the_surface(&mut gpu);
    let decode = decode_of(&surface);
    let adapt = OutputAdapt::for_window(AdaptTarget::sdr(), [&decode]);
    let pool = pattern_pool();
    let sdr = OutputColor::Sdr.encode_plan();
    let video = |x, y| decode.apply(pattern_sample(&pool, x, y, true));
    let osd = |x, y| pattern_sample(&pool, x, y, false);
    let after = |x, y| encoded(&sdr, adapt.apply(over(osd(x, y), video(x, y))));
    let apart = |x, y| encoded(&sdr, over(adapt.apply(osd(x, y)), adapt.apply(video(x, y))));
    let differ = (0..48)
        .flat_map(|y| (0..64).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            after(x, y)
                .iter()
                .zip(apart(x, y))
                .any(|(a, b)| a.abs_diff(b) > 4)
        })
        .count();
    assert!(differ > 100, "the two orders differ ({differ} pixels)");

    assert!(gpu.present(), "a frame");
    let image = gpu.read_output();
    let (count, worst) = mismatches(&image, after, 2);
    assert_eq!(count, 0, "after the composite (worst {worst})");

    drop(client);
    gpu.release_host_buffers();
    gpu.settle();
    gpu.finish();
}

/// The output's pixels as the CPU reference draws `picture` decoded with `ycbcr` and chroma
/// at `location` at the origin, 1:1, adapted to SDR as its window is (a YCbCr surface is
/// color-managed content: W1's window adaptation), over the opaque black clear.
fn ycbcr_reference(
    picture: &koke_render::reference::YcbcrPicture,
    depth: koke_color::ycbcr::CodeDepth,
    ycbcr: koke_color::ycbcr::YcbcrModel,
    location: koke_color::ycbcr::ChromaLocation,
) -> koke_render::reference::Image8 {
    use koke_color::{BufferFormat, Representation, SurfaceColorState, SurfaceDecode};
    use koke_geom::{Rect, Transform};
    use koke_render::EncodeDamage;
    use koke_render::ops::{DrawOp, Filter, Premultiplied, TextureColor, TextureDraw};
    use smithay::backend::allocator::Fourcc;

    let (w, h) = picture.size();
    let decode = SurfaceDecode::from_state(&SurfaceColorState {
        description: None,
        representation: Representation {
            ycbcr: Some(ycbcr),
            chroma_location: Some(location),
            ..Representation::default()
        },
        format: BufferFormat::Ycbcr420(depth),
    })
    .expect("a YCbCr decode");
    let dst = Rect::from_edges(0, 0, w as i32, h as i32).expect("a rect");
    let draw = TextureDraw {
        src: Rect::from_edges(0.0, 0.0, f64::from(w), f64::from(h)).expect("a rect"),
        dst,
        uv_transform: Transform::Normal,
        y_invert: false,
        alpha: 1.0,
        filter: Filter::Linear,
        color: TextureColor::decoded(decode, {
            let adapt = OutputAdapt::for_window(AdaptTarget::sdr(), [&decode]);
            (adapt.kind() != koke_color::AdaptKind::None).then_some(adapt)
        }),
        added_rows: 0,
    };
    let (out_w, out_h) = (160, 120);
    let mut scene = crate::vk_smithay::testing::ref_frame(out_w, out_h, Fourcc::Xrgb8888);
    scene.record(DrawOp::<koke_render::reference::RefTexture>::Clear {
        color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
        at: vec![Rect::from_edges(0, 0, out_w as i32, out_h as i32).expect("a rect")],
    });
    scene.record_ycbcr(picture, &draw, &[dst], false);
    scene.finish(&EncodeDamage::Full, None)
}

/// The test's picture of the client's 64x48 buffer: a Y ramp with a fine pattern, and
/// chroma steps and lines that tell the chroma locations apart (D3's L3 picture, smaller).
fn ycbcr_picture(depth: koke_color::ycbcr::CodeDepth) -> koke_render::reference::YcbcrPicture {
    use koke_color::ycbcr::CodeDepth;

    let scale: u16 = match depth {
        CodeDepth::Bits8 => 1,
        CodeDepth::Bits10 => 4,
    };
    koke_render::reference::YcbcrPicture::from_fn(
        (64, 48),
        depth,
        move |x, y| (16 + (x * 7 + y * 31 + (x * y) % 13) % 220) as u16 * scale,
        move |x, y| {
            let [cb, cr] = if x % 16 == 12 {
                [240, 16]
            } else {
                [
                    if x % 16 < 8 { 40 } else { 216 },
                    if y % 8 < 4 { 200 } else { 56 },
                ]
            };
            [cb * scale, cr * scale]
        },
    )
    .expect("a picture")
}

/// m5b-plan Q5's YUV element (4.2 step 5): a window showing an NV12 and then a P010 dmabuf
/// is drawn through its representation (BT.2020 in full range, chroma at type 2), within one
/// 8-bit code of the CPU reference everywhere on the 8-bit output; a commit of another
/// representation alone (BT.601 in limited range, chroma at type 5) is drawn in it at the
/// next frame (the surface's new color is a new element, drawn whole). The renderer
/// advertises the pairs its start-up check passed, as a started kokeWM's (W4; J-2964).
#[test]
fn a_ycbcr_window_is_drawn_in_its_representation() {
    use koke_color::ycbcr::{ChromaLocation, CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange};
    use koke_render::reference::{Tolerance, compare};
    use smithay::backend::allocator::{Fourcc, Modifier};
    use wayland_protocols::wp::color_representation::v1::client::wp_color_representation_surface_v1::{
        ChromaLocation as WireChroma, Coefficients, Range,
    };

    use crate::testkit::client::{DmabufCreate, DmabufSpec, DmabufSpecPlane};
    use crate::vk_smithay::testing::export_ycbcr;

    let mut gpu = GpuFixture::with_checked_client_formats("color-ycbcr-window");
    let mut client = gpu.fixture().connect().expect("a client");
    let manager = client.bind_color_representation(1).expect("a manager");
    let toplevel = gpu.fixture().map_toplevel(&mut client).expect("a toplevel");
    let object = client
        .get_representation(manager, toplevel)
        .expect("an object");
    let bt2020_full = YcbcrModel::new(YcbcrCoefficients::Bt2020, YcbcrRange::Full);
    let bt601_limited = YcbcrModel::new(YcbcrCoefficients::Bt601, YcbcrRange::Limited);
    let within_one = Tolerance::PlusMinus1 {
        max_off_by_one_fraction: 1.0,
    };

    let mut exports = Vec::new();
    for (format, depth) in [
        (Fourcc::Nv12, CodeDepth::Bits8),
        (Fourcc::P010, CodeDepth::Bits10),
    ] {
        let picture = ycbcr_picture(depth);
        let export = export_ycbcr(
            gpu.renderer().borrow().gpu(),
            format,
            Modifier::Linear,
            &picture,
        );
        let planes = export.planes();
        let spec = DmabufSpec {
            width: 64,
            height: 48,
            fourcc: format as u32,
            modifier: u64::from(Modifier::Linear),
            planes: planes
                .iter()
                .map(|p| DmabufSpecPlane {
                    fd: p.fd.try_clone_to_owned().expect("dup a plane fd"),
                    offset: p.offset,
                    stride: p.stride,
                })
                .collect(),
        };
        drop(planes);
        let buffer = client
            .create_dmabuf_with(spec, DmabufCreate::Immediate)
            .expect("a client dmabuf");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        client
            .set_coefficients_and_range(object, Coefficients::Bt2020, Range::Full)
            .expect("a set");
        client
            .set_chroma_location(object, WireChroma::Type2)
            .expect("a set");
        client.attach_buffer(toplevel, buffer).expect("an attach");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        // The device's fill ends; the commit waits for its implicit write fence.
        gpu.settle();
        gpu.fixture()
            .pump_until(&mut [&mut client], |f, _| {
                f.census().count(crate::app::census_keys::FENCE_WAITS) == 0
            })
            .expect("the commit applies once the device's fill signals");
        assert!(gpu.present(), "{format:?}: a frame");
        let actual = gpu.read_output();
        let expected = ycbcr_reference(&picture, depth, bt2020_full, ChromaLocation::Type2);
        if let Err(diff) = compare(&expected, &actual, within_one) {
            panic!("{format:?}: {diff:?}");
        }

        client
            .set_coefficients_and_range(object, Coefficients::Bt601, Range::Limited)
            .expect("a set");
        client
            .set_chroma_location(object, WireChroma::Type5)
            .expect("a set");
        client.commit(toplevel).expect("the representation alone");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        assert!(
            gpu.present(),
            "{format:?}: a frame of the new representation"
        );
        let actual = gpu.read_output();
        let expected = ycbcr_reference(&picture, depth, bt601_limited, ChromaLocation::Type5);
        if let Err(diff) = compare(&expected, &actual, within_one) {
            panic!("{format:?} after the representation alone: {diff:?}");
        }
        gpu.release_host_buffers();
        gpu.settle();
        exports.push(export);
    }

    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    drop(exports);
    gpu.finish();
}
