// SPDX-License-Identifier: GPL-3.0-or-later
//! The client buffers M5b advertises, on a real start of kokewm (m5b-plan 6.1's smoke, W4):
//! the dmabuf feedback offers NV12 and the 10-bit RGB formats with the modifiers the start-up
//! check passed, and a window of such a dmabuf, exported and filled with known codes by the
//! test client's own device (`client_buffers`; CP-M5b-1 (g), J-2537), shows on the SDR screen
//! what the CPU reference draws of it within a code: NV12 of LINEAR and 4_TILED, with kokeWM's
//! default representation and with the one a client sets (color-representation-v1), and
//! XRGB2101010 and ABGR2101010, untagged (their codes) and in st2084_pq on BT.2020 (what Mesa's
//! WSI sends for HDR10).

use std::time::Duration;

use koke_color::ycbcr::{ChromaLocation, CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange};
use koke_color::{BufferFormat, NamedPrimaries, Representation, SurfaceColorState, Tf};
use koke_gpu::{Fourcc, Modifier};
use koke_render::reference::YcbcrPicture;
use kokewm_core::testkit::client::{
    ClientToplevel, DmabufCreate, DmabufFeedbackReport, ParamsRequest, TestClient,
};

use crate::artifacts::Artifacts;
use crate::client_buffers::{ClientDevice, ClientDmabuf};
use crate::color_reference::{self as reference, WindowColor, await_shown};
use crate::deadline::poll;
use crate::image::RgbImage;
use crate::nested_session::{Host, NestedSession};
use crate::sway::HostRenderer;

const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);
/// The buffers' size: even, as 4:2:0 needs, and in 4x4 blocks.
const SIZE: (u32, u32) = (64, 48);
/// I915_FORMAT_MOD_4_TILED: what VA-API decodes into (m5b Y0b).
const I915_4_TILED: Modifier = Modifier(0x0100_0000_0000_0009);
/// The XML's numbers: coefficients bt2020, range full, chroma location type_2; transfer
/// function st2084_pq, primaries bt2020, render intent perceptual.
const BT2020_COEFFICIENTS: u32 = 6;
const FULL_RANGE: u32 = 1;
const CHROMA_TYPE_2: u32 = 3;
const PQ: u32 = 11;
const BT2020: u32 = 6;
const PERCEPTUAL: u32 = 0;

/// Round trips with `client` until `done` holds.
fn until(client: &mut TestClient, what: &str, done: impl Fn(&TestClient) -> bool) {
    let reached = poll(TIMEOUT, POLL, || {
        client
            .roundtrip_blocking()
            .unwrap_or_else(|e| panic!("{what}: the connection to kokewm failed: {e:?}"));
        done(client).then_some(())
    });
    assert!(reached.is_some(), "{what}: not within {TIMEOUT:?}");
}

/// The default dmabuf feedback kokewm tells `client`.
fn feedback(client: &mut TestClient) -> DmabufFeedbackReport {
    client
        .request_dmabuf_feedback()
        .expect("the default feedback");
    until(client, "the default feedback", |c| {
        c.dmabuf_feedback().is_some()
    });
    client.dmabuf_feedback().expect("the feedback").clone()
}

/// Whether `feedback` offers `format` with `modifier`.
fn offers(feedback: &DmabufFeedbackReport, format: Fourcc, modifier: Modifier) -> bool {
    feedback
        .tranches
        .iter()
        .any(|t| t.formats.contains(&(format.0, modifier.0)))
}

/// A configured toplevel of `client`, not yet mapped.
fn configured(client: &mut TestClient) -> ClientToplevel {
    let toplevel = client.create_toplevel().expect("a toplevel");
    until(client, "the configure", |c| c.is_configured(toplevel));
    toplevel
}

/// Shows `dmabuf` in `toplevel` (its first buffer if `first`), and keeps the client's buffer.
fn show(client: &mut TestClient, toplevel: ClientToplevel, dmabuf: &ClientDmabuf, first: bool) {
    let buffer = client
        .create_dmabuf_with(dmabuf.spec(), DmabufCreate::Immediate)
        .expect("a client dmabuf");
    client.roundtrip_blocking().expect("the buffer's creation");
    if first {
        client
            .ack_configure_and_attach_buffer(toplevel, buffer)
            .expect("the first buffer");
    } else {
        client.attach_buffer(toplevel, buffer).expect("an attach");
    }
    client.roundtrip_blocking().expect("the commit");
}

/// The color state of an NV12 surface read as `representation`, untagged.
fn nv12_in(representation: Representation) -> SurfaceColorState {
    SurfaceColorState {
        description: None,
        representation,
        format: BufferFormat::Ycbcr420(CodeDepth::Bits8),
    }
}

/// The test's YCbCr picture (8-bit): a Y ramp with a fine pattern, and chroma steps and
/// lines that tell the chroma locations apart (koke-render's D3 picture, smaller).
fn ycbcr_picture() -> YcbcrPicture {
    YcbcrPicture::from_fn(
        SIZE,
        CodeDepth::Bits8,
        |x, y| (16 + (x * 7 + y * 31 + (x * y) % 13) % 220) as u16,
        |x, y| {
            if x % 16 == 12 {
                [240, 16]
            } else {
                [
                    if x % 16 < 8 { 40 } else { 216 },
                    if y % 8 < 4 { 200 } else { 56 },
                ]
            }
        },
    )
    .expect("a picture")
}

/// m5b-plan 6.1's `nested_yuv_nv12` (W4 and the YUV element): kokewm offers NV12 with LINEAR
/// and 4_TILED, and a window of an NV12 dmabuf the client's device filled shows the picture
/// as the reference draws it within a code: of LINEAR in kokeWM's default representation (no
/// color-representation object, as a client that has none sends), then of 4_TILED in BT.2020
/// full range with chroma at type 2 (the set the client commits with the buffer).
#[test]
fn nested_yuv_nv12() {
    let mut s = NestedSession::start(
        Artifacts::new("nested_yuv_nv12"),
        Host::full_hd(HostRenderer::Vulkan, 1.0),
        &[],
    );
    let mut client = s.kokewm.connect();
    let feedback = feedback(&mut client);
    for modifier in [Modifier::LINEAR, I915_4_TILED] {
        assert!(
            offers(&feedback, Fourcc::NV12, modifier),
            "NV12 {modifier:?}: {feedback:?}"
        );
    }
    let device = ClientDevice::open(feedback.main_device);
    let picture = ycbcr_picture();
    let toplevel = configured(&mut client);

    let linear = device
        .ycbcr(Fourcc::NV12, Modifier::LINEAR, &picture)
        .expect("an NV12 export of LINEAR");
    show(&mut client, toplevel, &linear, true);
    await_shown(
        &s.sway,
        &s.artifacts,
        "nv12 linear default",
        &reference::ycbcr_shown(&picture, &nv12_in(Representation::default())),
        1,
    );

    let manager = client.bind_color_representation(1).expect("a manager");
    let object = client
        .get_representation(manager, toplevel)
        .expect("an object");
    client
        .set_coefficients_and_range(object, BT2020_COEFFICIENTS, FULL_RANGE)
        .expect("a set");
    client
        .set_chroma_location(object, CHROMA_TYPE_2)
        .expect("a set");
    let tiled = device
        .ycbcr(Fourcc::NV12, I915_4_TILED, &picture)
        .expect("an NV12 export of 4_TILED");
    show(&mut client, toplevel, &tiled, false);
    let set = Representation {
        ycbcr: Some(YcbcrModel::new(YcbcrCoefficients::Bt2020, YcbcrRange::Full)),
        chroma_location: Some(ChromaLocation::Type2),
        ..Representation::default()
    };
    await_shown(
        &s.sway,
        &s.artifacts,
        "nv12 4-tiled bt2020 full type 2",
        &reference::ycbcr_shown(&picture, &nv12_in(set)),
        1,
    );

    drop(client);
    s.close_from_host();
}

/// The 10-bit codes of the RGB10 test's 4x4 block at (`x`, `y`) in its buffer of number
/// `case`: distinct across the buffer, opaque, and shifted from case to case, so that the
/// screen of a case is not the next one's.
fn rgb10_codes(case: u32, x: u32, y: u32) -> [u32; 4] {
    let (bx, by) = (x / 4, y / 4);
    let red = ((by * 16 + bx) * 1023 / 191 + case * 97) % 1024;
    [red, 1023 - red, (red * 7 + 3) % 1024, 3]
}

/// m5b-plan 6.1's `nested_rgb10_dmabuf` (D0 on a real start): kokewm offers XRGB2101010 and
/// ABGR2101010 with LINEAR and 4_TILED, and a window of such a dmabuf the client's device
/// rendered shows its 10-bit codes within a code of 8 bits untagged, and through the
/// reference's decode, curve and encode in st2084_pq on BT.2020 (HDR10's format and
/// description).
#[test]
fn nested_rgb10_dmabuf() {
    let mut s = NestedSession::start(
        Artifacts::new("nested_rgb10_dmabuf"),
        Host::full_hd(HostRenderer::Vulkan, 1.0),
        &[],
    );
    let mut client = s.kokewm.connect();
    let feedback = feedback(&mut client);
    let device = ClientDevice::open(feedback.main_device);
    let manager = client.bind_color_manager(2).expect("a manager");
    let toplevel = configured(&mut client);
    let texel = |case: u32, x: u32, y: u32| {
        let [r, g, b, _] = rgb10_codes(case, x, y);
        let unorm = |c: u32| f64::from(c) / 1023.0;
        [unorm(r), unorm(g), unorm(b), 1.0]
    };
    let picture = |window: &WindowColor, case: u32| {
        RgbImage::from_fn(SIZE.0, SIZE.1, |x, y| window.shown(texel(case, x, y)))
    };
    let untagged = WindowColor::of(&SurfaceColorState::untagged(BufferFormat::Unorm10Rgb));
    let pq = WindowColor::of(&SurfaceColorState {
        description: Some(reference::described(Tf::St2084Pq, NamedPrimaries::Bt2020)),
        ..SurfaceColorState::untagged(BufferFormat::Unorm10Rgb)
    });

    let mut shown: Option<RgbImage> = None;
    let cases = [Fourcc::XRGB2101010, Fourcc::ABGR2101010]
        .into_iter()
        .flat_map(|format| [Modifier::LINEAR, I915_4_TILED].map(|modifier| (format, modifier)));
    for (number, (format, modifier)) in (0..).zip(cases) {
        let case = format!("{format:?} {modifier:?}");
        assert!(offers(&feedback, format, modifier), "{case}: {feedback:?}");
        let expected = picture(&untagged, number);
        if let Some(before) = &shown {
            assert!(
                before.diff_at(&expected, (0, 0)).max > 1,
                "{case}: the screen of the case before would pass for this one"
            );
        }
        let dmabuf = device.rgb10(format, modifier, SIZE, |x, y| rgb10_codes(number, x, y));
        show(&mut client, toplevel, &dmabuf, shown.is_none());
        await_shown(
            &s.sway,
            &s.artifacts,
            &format!("{case} untagged"),
            &expected,
            1,
        );
        shown = Some(expected);
    }

    let color = client
        .get_color_surface(manager, toplevel)
        .expect("a color object");
    let creator = client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(PQ),
        ParamsRequest::PrimariesNamed(BT2020),
    ] {
        client.params(creator, request).expect("a request");
    }
    let description = client.create_from_params(creator).expect("a description");
    until(&mut client, "the description", |c| {
        !c.image_description_events(description).is_empty()
    });
    client
        .set_surface_description(color, description, PERCEPTUAL)
        .expect("a set");
    let dmabuf = device.rgb10(Fourcc::ABGR2101010, Modifier::LINEAR, SIZE, |x, y| {
        rgb10_codes(0, x, y)
    });
    show(&mut client, toplevel, &dmabuf, false);
    assert!(pq.is_hdr());
    await_shown(&s.sway, &s.artifacts, "AB30 pq", &picture(&pq, 0), 1);

    drop(client);
    s.close_from_host();
}
