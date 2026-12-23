// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 of dog3 (feature `gpu-tests`): the user's Firefox ended with `invalid_wl_buffer` in
//! Google Meet, whose WebRTC frames have odd sizes. An odd NV12 frame in an even buffer is a
//! buffer, drawn without the image's added column and row; a frame the renderer cannot use
//! leaves its client connected, is drawn black, is not imported again while it lives, and
//! logs one line, with nothing from Smithay frame after frame.

use koke_color::ycbcr::{ChromaLocation, CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange};
use koke_render::reference::{Image8, Tolerance, YcbcrPicture, compare};
use smithay::backend::allocator::{Fourcc, Modifier};
use wayland_protocols::wp::color_representation::v1::client::wp_color_representation_surface_v1::{
    ChromaLocation as WireChroma, Coefficients, Range,
};

use crate::app::census_keys::FENCE_WAITS;
use crate::drm_modifiers::I915_4_TILED;
use crate::testkit::client::{
    BufferState, ClientBuffer, ClientToplevel, DmabufCreate, DmabufSpec, DmabufSpecPlane,
    TestClient,
};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::log_capture::capture;
use crate::vk_smithay::cache::{DMABUF_CACHE, UNUSABLE_DMABUFS};
use crate::vk_smithay::testing::{export_planes, export_ycbcr};

/// The output's size (`GpuFixture`).
const OUTPUT: (u32, u32) = (160, 120);

/// The client's view of `export`, `(w, h)` of `fourcc` and `modifier`, each plane's stride
/// replaced by `strides` where given.
fn spec(
    export: &koke_gpu::ExportedDmabuf,
    (w, h): (u32, u32),
    fourcc: Fourcc,
    modifier: Modifier,
    strides: &[Option<u32>],
) -> DmabufSpec {
    let planes = export.planes();
    DmabufSpec {
        width: i32::try_from(w).expect("a width"),
        height: i32::try_from(h).expect("a height"),
        fourcc: fourcc as u32,
        modifier: u64::from(modifier),
        planes: planes
            .iter()
            .enumerate()
            .map(|(i, p)| DmabufSpecPlane {
                fd: p.fd.try_clone_to_owned().expect("dup a plane fd"),
                offset: p.offset,
                stride: strides.get(i).copied().flatten().unwrap_or(p.stride),
            })
            .collect(),
    }
}

/// The 64 x 48 picture of the device's buffer: a Y ramp and chroma steps where `(w, h)`
/// is the client's frame, and the maximum luma code in the column and row outside it.
fn picture_in_64x48((w, h): (u32, u32), padding: bool) -> YcbcrPicture {
    let luma = |x: u32, y: u32| (16 + (x * 7 + y * 31 + (x * y) % 13) % 220) as u16;
    YcbcrPicture::from_fn(
        (64, 48),
        CodeDepth::Bits8,
        |x, y| {
            if x < w && y < h {
                luma(x, y)
            } else if padding {
                255
            } else {
                luma(x.min(w - 1), y.min(h - 1))
            }
        },
        |x, y| {
            [
                if x % 16 < 8 { 40 } else { 216 },
                if y % 8 < 4 { 200 } else { 56 },
            ]
        },
    )
    .expect("a picture")
}

/// What the output shows of `picture`'s `(w, h)` frame drawn 1:1 at the origin, decoded
/// as BT.2020 full range with chroma at type 2, adapted to SDR, over the opaque black clear.
fn reference(picture: &YcbcrPicture, (w, h): (u32, u32)) -> Image8 {
    use koke_color::{
        AdaptTarget, BufferFormat, OutputAdapt, Representation, SurfaceColorState, SurfaceDecode,
    };
    use koke_geom::{Rect, Transform};
    use koke_render::EncodeDamage;
    use koke_render::ops::{DrawOp, Filter, Premultiplied, TextureColor, TextureDraw};

    let decode = SurfaceDecode::from_state(&SurfaceColorState {
        description: None,
        representation: Representation {
            ycbcr: Some(model()),
            chroma_location: Some(ChromaLocation::Type2),
            ..Representation::default()
        },
        format: BufferFormat::Ycbcr420(CodeDepth::Bits8),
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
    let mut scene = crate::vk_smithay::testing::ref_frame(OUTPUT.0, OUTPUT.1, Fourcc::Xrgb8888);
    scene.record(DrawOp::<koke_render::reference::RefTexture>::Clear {
        color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
        at: vec![Rect::from_edges(0, 0, OUTPUT.0 as i32, OUTPUT.1 as i32).expect("a rect")],
    });
    scene.record_ycbcr(picture, &draw, &[dst], false);
    scene.finish(&EncodeDamage::Full, None)
}

fn model() -> YcbcrModel {
    YcbcrModel::new(YcbcrCoefficients::Bt2020, YcbcrRange::Full)
}

/// A client with a mapped toplevel whose surface's buffers are BT.2020 full range, chroma at
/// type 2.
fn ycbcr_client(gpu: &mut GpuFixture) -> (TestClient, ClientToplevel) {
    let mut client = gpu.fixture().connect().expect("a client");
    let manager = client.bind_color_representation(1).expect("a manager");
    let toplevel = gpu.fixture().map_toplevel(&mut client).expect("a toplevel");
    let object = client
        .get_representation(manager, toplevel)
        .expect("an object");
    client
        .set_coefficients_and_range(object, Coefficients::Bt2020, Range::Full)
        .expect("a set");
    client
        .set_chroma_location(object, WireChroma::Type2)
        .expect("a set");
    (client, toplevel)
}

/// Attaches `buffer` to `toplevel` and waits until the commit applies (the device's fill
/// signals), then presents a frame.
fn show(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    buffer: ClientBuffer,
) {
    client.attach_buffer(toplevel, buffer).expect("an attach");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    gpu.settle();
    gpu.fixture()
        .pump_until(&mut [client], |f, _| f.census().count(FENCE_WAITS) == 0)
        .expect("the commit applies");
    assert!(gpu.present(), "a frame");
}

fn count(gpu: &mut GpuFixture, key: koke_resource::census::CensusKey) -> u64 {
    gpu.env().census().snapshot().count(key)
}

/// The user's crash (dog3, Google Meet): a video client's NV12 frame of a WebRTC size with an
/// odd side (853 x 480), made the way VA-API and the device make it (an even allocation whose
/// picture is the odd crop), created with `create_immed`. It was refused and the client died
/// with `invalid_wl_buffer` (error 7); it is a buffer now, imported at 854 x 480.
#[test]
fn an_nv12_frame_of_odd_webrtc_size_is_a_buffer_not_a_protocol_error() {
    let mut gpu = GpuFixture::with_checked_client_formats(
        "an_nv12_frame_of_odd_webrtc_size_is_a_buffer_not_a_protocol_error",
    );
    let mut client = gpu.fixture().connect().expect("a client");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let nv12_mod =
        if gpu
            .renderer()
            .borrow()
            .dmabuf_formats()
            .contains(&smithay::backend::allocator::Format {
                code: Fourcc::Nv12,
                modifier: I915_4_TILED,
            })
        {
            I915_4_TILED
        } else {
            Modifier::Linear
        };
    let export = export_planes(
        gpu.renderer().borrow().gpu(),
        Fourcc::Nv12,
        nv12_mod,
        2,
        (854, 480),
    );
    let buffer = client
        .create_dmabuf_with(
            spec(&export, (853, 480), Fourcc::Nv12, nv12_mod, &[]),
            DmabufCreate::Immediate,
        )
        .expect("a client dmabuf");
    gpu.fixture()
        .roundtrip(&mut client)
        .expect("no protocol error");
    assert_eq!(client.buffer_state(buffer), Some(BufferState::Created));
    assert_eq!(
        (
            count(&mut gpu, DMABUF_CACHE),
            count(&mut gpu, UNUSABLE_DMABUFS)
        ),
        (1, 0),
        "the check imported it"
    );
    client.destroy_dmabuf(buffer).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    drop(export);
    gpu.finish();
}

/// m1a-plan F29's guard holds whatever else the buffer is: a `create_immed` buffer whose
/// planes are memfds, not dma-bufs, ends its client with `invalid_wl_buffer` even when it is
/// also an odd 4:2:0 frame or has a modifier the renderer does not sample, either of which
/// alone is a buffer the renderer cannot use (the client stays). The fds are judged first.
#[test]
fn a_buffer_of_planes_that_are_not_dmabufs_ends_its_client_whatever_else_it_is() {
    use crate::drm_modifiers::I915_4_TILED_DG2_MC_CCS;
    use crate::testkit::client::ClientError;
    use crate::testkit::fixture::FixtureError;
    use wayland_client::backend::WaylandError;

    let mut gpu = GpuFixture::with_checked_client_formats(
        "a_buffer_of_planes_that_are_not_dmabufs_ends_its_client_whatever_else_it_is",
    );
    for (name, fourcc, modifier, (w, h)) in [
        ("an odd NV12 frame", Fourcc::Nv12, I915_4_TILED, (853, 480)),
        (
            "an implicit-modifier NV12",
            Fourcc::Nv12,
            Modifier::Invalid,
            (64, 48),
        ),
        (
            "an unsampled modifier",
            Fourcc::Xrgb8888,
            I915_4_TILED_DG2_MC_CCS,
            (64, 48),
        ),
    ] {
        let mut client = gpu.fixture().connect().expect("a client");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        let memfd = rustix::fs::memfd_create("not-a-dmabuf", rustix::fs::MemfdFlags::CLOEXEC)
            .expect("a memfd");
        rustix::fs::ftruncate(&memfd, 4 << 20).expect("its size");
        let planes = if fourcc == Fourcc::Nv12 { 2 } else { 1 };
        let spec = DmabufSpec {
            width: w,
            height: h,
            fourcc: fourcc as u32,
            modifier: u64::from(modifier),
            planes: (0..planes)
                .map(|i| DmabufSpecPlane {
                    fd: memfd.try_clone().expect("dup the memfd"),
                    offset: i * 1024 * 512,
                    stride: 1024,
                })
                .collect(),
        };
        client
            .create_dmabuf_with(spec, DmabufCreate::Immediate)
            .expect("a client dmabuf");
        let ended = gpu.fixture().settle(&mut [&mut client]);
        assert!(
            matches!(
                ended,
                Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(ref e))))
                    if e.code == 7
            ),
            "{name}: invalid_wl_buffer: {ended:?}"
        );
        assert_eq!(
            count(&mut gpu, UNUSABLE_DMABUFS),
            0,
            "{name}: not remembered"
        );
        drop(client);
        gpu.fixture().settle(&mut []).expect("settled");
    }
    gpu.settle();
    gpu.finish();
}

/// An odd NV12 frame (63 x 47 in a 64 x 48 buffer whose added column and row hold the
/// maximum luma code) is drawn 1:1 as the reference draws the frame alone, within one 8-bit
/// code over the whole output: its last column and row are the frame's, and nothing of the
/// added ones shows.
#[test]
fn an_odd_nv12_frame_is_drawn_without_its_added_column_and_row() {
    let mut gpu = GpuFixture::with_checked_client_formats(
        "an_odd_nv12_frame_is_drawn_without_its_added_column_and_row",
    );
    let (mut client, toplevel) = ycbcr_client(&mut gpu);
    let frame = (63, 47);
    let picture = picture_in_64x48(frame, true);
    let export = export_ycbcr(
        gpu.renderer().borrow().gpu(),
        Fourcc::Nv12,
        Modifier::Linear,
        &picture,
    );
    let buffer = client
        .create_dmabuf_with(
            spec(&export, frame, Fourcc::Nv12, Modifier::Linear, &[]),
            DmabufCreate::Immediate,
        )
        .expect("a client dmabuf");
    gpu.fixture()
        .roundtrip(&mut client)
        .expect("no protocol error");
    show(&mut gpu, &mut client, toplevel, buffer);
    let actual = gpu.read_output();
    let expected = reference(&picture_in_64x48(frame, false), frame);
    let within_one = Tolerance::PlusMinus1 {
        max_off_by_one_fraction: 1.0,
    };
    if let Err(diff) = compare(&expected, &actual, within_one) {
        panic!("the odd frame: {diff:?}");
    }
    gpu.release_host_buffers();
    client.destroy_toplevel(toplevel).expect("destroyed");
    client.destroy_dmabuf(buffer).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    drop(export);
    gpu.finish();
}

/// A frame the renderer cannot use (an odd 63 x 47 NV12 frame with a tight LINEAR pitch of
/// 63 bytes, which cannot hold the even image): its `create_immed` leaves the client
/// connected and logs one WARN line; the renderer remembers it (`vk_smithay.unusable_dmabufs`)
/// and draws it as opaque black in place of the frame shown before it; five more commits of
/// it, each presented, import nothing again and log nothing from Smithay. Its destroy, and
/// `invalidate_caches`, forget it.
#[test]
fn an_unusable_frame_leaves_its_client_connected_and_is_drawn_black() {
    let mut gpu = GpuFixture::with_checked_client_formats(
        "an_unusable_frame_leaves_its_client_connected_and_is_drawn_black",
    );
    let (mut client, toplevel) = ycbcr_client(&mut gpu);
    let picture = picture_in_64x48((64, 48), false);
    let export = export_ycbcr(
        gpu.renderer().borrow().gpu(),
        Fourcc::Nv12,
        Modifier::Linear,
        &picture,
    );
    let good = client
        .create_dmabuf_with(
            spec(&export, (64, 48), Fourcc::Nv12, Modifier::Linear, &[]),
            DmabufCreate::Immediate,
        )
        .expect("a client dmabuf");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    show(&mut gpu, &mut client, toplevel, good);
    let before = gpu.read_output();
    let lit = |image: &Image8| {
        (0..47)
            .flat_map(|y| (0..63).map(move |x| (x, y)))
            .filter(|&(x, y)| image.rgba(x, y)[..3] != [0, 0, 0])
            .count()
    };
    assert!(lit(&before) > 63 * 47 / 2, "the good frame shows");

    let ((tight, after), log) = capture(|| {
        let tight = client
            .create_dmabuf_with(
                spec(
                    &export,
                    (63, 47),
                    Fourcc::Nv12,
                    Modifier::Linear,
                    &[Some(63)],
                ),
                DmabufCreate::Immediate,
            )
            .expect("a client dmabuf");
        gpu.fixture()
            .roundtrip(&mut client)
            .expect("no protocol error");
        assert_eq!(client.buffer_state(tight), Some(BufferState::Created));
        for frame in 0..5 {
            if frame > 0 {
                gpu.release_host_buffers();
            }
            show(&mut gpu, &mut client, toplevel, tight);
        }
        (tight, gpu.read_output())
    });
    assert_eq!(
        lit(&after),
        0,
        "drawn opaque black in place of the good frame"
    );
    assert_eq!(count(&mut gpu, UNUSABLE_DMABUFS), 1, "remembered");
    let rejected = log.lines("dmabuf import rejected");
    assert_eq!(rejected.len(), 1, "{rejected:#?}");
    assert_eq!(rejected[0].field("kind"), Some("extent"));
    assert_eq!(rejected[0].field("size"), Some("63x47"));
    assert_eq!(
        log.lines("a client dmabuf is drawn as black").len(),
        0,
        "no frame imported it again"
    );
    let smithay: Vec<_> = log
        .at_or_above(tracing::Level::WARN)
        .into_iter()
        .filter(|e| e.target.starts_with("smithay"))
        .collect();
    assert!(smithay.is_empty(), "{smithay:#?}");

    client.attach_buffer(toplevel, good).expect("an attach");
    client.destroy_dmabuf(tight).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    gpu.release_host_buffers();
    gpu.settle();
    assert_eq!(
        count(&mut gpu, UNUSABLE_DMABUFS),
        0,
        "forgotten with its wl_buffer"
    );

    let again = client
        .create_dmabuf_with(
            spec(
                &export,
                (63, 47),
                Fourcc::Nv12,
                Modifier::Linear,
                &[Some(63)],
            ),
            DmabufCreate::Immediate,
        )
        .expect("a client dmabuf");
    gpu.fixture()
        .roundtrip(&mut client)
        .expect("no protocol error");
    assert_eq!(count(&mut gpu, UNUSABLE_DMABUFS), 1);
    gpu.renderer().borrow_mut().invalidate_caches();
    assert_eq!(count(&mut gpu, UNUSABLE_DMABUFS), 0, "invalidated");

    client.destroy_toplevel(toplevel).expect("destroyed");
    for buffer in [good, again] {
        client.destroy_dmabuf(buffer).expect("destroyed");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    drop(export);
    gpu.finish();
}

/// CXM4-2: the host out of memory as the import asks the driver which memory types the
/// dmabuf may be imported to (`vkGetMemoryFdPropertiesKHR`) is for now, as every other
/// allocation of the import is (J-8171): the `create_immed` buffer is created, is not
/// remembered as unusable, and is drawn once memory is back.
#[test]
fn a_memory_query_out_of_host_memory_leaves_the_buffer_usable() {
    let mut gpu = GpuFixture::with_checked_client_formats(
        "a_memory_query_out_of_host_memory_leaves_the_buffer_usable",
    );
    let (mut client, toplevel) = ycbcr_client(&mut gpu);
    let picture = picture_in_64x48((64, 48), false);
    let export = export_ycbcr(
        gpu.renderer().borrow().gpu(),
        Fourcc::Nv12,
        Modifier::Linear,
        &picture,
    );
    koke_gpu::testing::fail_dmabuf_memory_query(gpu.renderer().borrow().gpu());
    let buffer = client
        .create_dmabuf_with(
            spec(&export, (64, 48), Fourcc::Nv12, Modifier::Linear, &[]),
            DmabufCreate::Immediate,
        )
        .expect("a client dmabuf");
    gpu.fixture()
        .roundtrip(&mut client)
        .expect("no protocol error");
    assert_eq!(client.buffer_state(buffer), Some(BufferState::Created));
    assert_eq!(
        count(&mut gpu, UNUSABLE_DMABUFS),
        0,
        "not remembered as unusable"
    );
    show(&mut gpu, &mut client, toplevel, buffer);
    let shown = gpu.read_output();
    let lit = (0..47)
        .flat_map(|y| (0..63).map(move |x| (x, y)))
        .filter(|&(x, y)| shown.rgba(x, y)[..3] != [0, 0, 0])
        .count();
    assert!(lit > 63 * 47 / 2, "drawn once memory is back: {lit}");

    client.destroy_toplevel(toplevel).expect("destroyed");
    client.destroy_dmabuf(buffer).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    drop(export);
    gpu.finish();
}

/// CXM4-4: a `create_immed` buffer of an advertised format and modifier with more planes than
/// the modifier has, each from a dma-buf of its own, is the client's error before its planes'
/// BOs are judged: it ends its client with `invalid_wl_buffer` (error 7) and is not
/// remembered as unusable.
#[test]
fn a_buffer_of_too_many_planes_in_separate_bos_ends_its_client() {
    use crate::testkit::client::ClientError;
    use crate::testkit::fixture::FixtureError;
    use wayland_client::backend::WaylandError;

    let mut gpu = GpuFixture::with_checked_client_formats(
        "a_buffer_of_too_many_planes_in_separate_bos_ends_its_client",
    );
    let mut client = gpu.fixture().connect().expect("a client");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let exports: Vec<_> = (0..2)
        .map(|_| {
            export_planes(
                gpu.renderer().borrow().gpu(),
                Fourcc::Xrgb8888,
                Modifier::Linear,
                1,
                (64, 48),
            )
        })
        .collect();
    let planes = exports
        .iter()
        .map(|export| {
            let planes = export.planes();
            DmabufSpecPlane {
                fd: planes[0].fd.try_clone_to_owned().expect("dup a plane fd"),
                offset: planes[0].offset,
                stride: planes[0].stride,
            }
        })
        .collect();
    let spec = DmabufSpec {
        width: 64,
        height: 48,
        fourcc: Fourcc::Xrgb8888 as u32,
        modifier: u64::from(Modifier::Linear),
        planes,
    };
    client
        .create_dmabuf_with(spec, DmabufCreate::Immediate)
        .expect("a client dmabuf");
    let ended = gpu.fixture().settle(&mut [&mut client]);
    assert!(
        matches!(
            ended,
            Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(ref e))))
                if e.code == 7
        ),
        "invalid_wl_buffer: {ended:?}"
    );
    assert_eq!(count(&mut gpu, UNUSABLE_DMABUFS), 0, "not remembered");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    drop(exports);
    gpu.finish();
}
