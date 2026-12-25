// SPDX-License-Identifier: GPL-3.0-or-later
//! W1's L3 on an HDR10 output (m5b-plan W1, J-2920's open item; CP-M5b-3's fix batch): a
//! window of an 8-bit pattern described as PQ on BT.2020, drawn by the TTY mode on the real
//! GPU into the 10-bit buffers of a `FakeScanout` with DP-2's HDR choice and read back by an
//! independent device, is on the screen as the CPU reference decodes it (koke-color's
//! `SurfaceDecode::apply`), adapts it to the output's drawing color (`OutputAdapt` of the
//! window) and encodes it (the output's PQ `EncodePlan`): every channel within two codes, or
//! within the FP16 scene's leak (`koke_render::reference::compare_pq`); the same pattern
//! untagged is its codes read as the blend space, encoded by PQ, within a code.

use koke_color::{
    AlphaMode, BufferFormat, EncodePlan, ImageDescription, NamedPrimaries, OutputAdapt,
    ParametricParams, PrimariesParam, Representation, SurfaceColorState, SurfaceDecode, Tf,
};
use koke_gpu::testing::{GpuTestEnv, SecondDevice};
use koke_render::reference::{Image10, PqTolerance, compare_10bit, compare_pq};
use smithay::backend::allocator::{Buffer as _, Fourcc};
use wayland_client::protocol::wl_shm;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use super::{LIMITS, Session, hdr};
use crate::backend::tty::color::ConnectorColor as _;
use crate::testkit::client::{
    PATTERN_OFFSET, PATTERN_POOL_LEN, PATTERN_STRIDE, ParamsRequest, ShmContents, TestClient,
    pattern_byte,
};
use crate::vk_smithay::formats::fourcc_to_gpu;
use crate::vk_smithay::testing::read_back;

/// The output's mode, at scale 1.
const MODE: (i32, i32) = (320, 240);
/// The pattern buffer's size.
const WINDOW: (u32, u32) = (64, 48);
const PERCEPTUAL: u32 = 0;

/// The premultiplied sample of texel (`x`, `y`) of the opaque pattern buffer (XRGB8888: B,
/// G, R in memory), as a UNORM view reads it.
fn pattern_sample(x: u32, y: u32) -> [f64; 4] {
    let at = usize::try_from(PATTERN_OFFSET).expect("an offset")
        + y as usize * usize::try_from(PATTERN_STRIDE).expect("a stride")
        + 4 * x as usize;
    let len = usize::try_from(PATTERN_POOL_LEN).expect("a length");
    assert!(at + 3 < len);
    let unorm = |i: usize| f64::from(pattern_byte(i)) / 255.0;
    [unorm(at + 2), unorm(at + 1), unorm(at), 1.0]
}

/// The window's 64 x 48 pixels on the screen of `s`, as `second` reads the 10-bit frame.
fn window_on_screen(s: &mut Session, second: &SecondDevice) -> Image10 {
    let snapshot = s.app.runtime.state().scene_snapshot();
    let [window] = &snapshot.windows[..] else {
        panic!("one window, not {}", snapshot.windows.len());
    };
    let (left, top) = (window.loc.x() as u32, window.loc.y() as u32);
    let buffer = s.chain().on_screen().expect("a frame on the screen");
    let code = buffer.format().code;
    assert!(
        matches!(code, Fourcc::Xrgb2101010 | Fourcc::Argb2101010),
        "a 10-bit frame: {code:?}"
    );
    let width = u32::try_from(buffer.size().w).expect("a width");
    let height = u32::try_from(buffer.size().h).expect("a height");
    assert!(
        left + WINDOW.0 <= width && top + WINDOW.1 <= height,
        "the window is shown whole"
    );
    let screen = Image10 {
        width,
        height,
        stride: width * 4,
        format: fourcc_to_gpu(code),
        bytes: read_back(second, &buffer),
    };
    Image10::from_fn(WINDOW.0, WINDOW.1, screen.format, |x, y| {
        screen.rgba(left + x, top + y)
    })
}

/// The 10-bit codes `encode` gives each opaque blend-space pixel `rgba(x, y)` of the window.
fn expected(
    encode: &EncodePlan,
    format: koke_gpu::Fourcc,
    rgba: impl Fn(u32, u32) -> [f64; 4],
) -> Image10 {
    Image10::from_fn(WINDOW.0, WINDOW.1, format, |x, y| {
        let [r, g, b, _] = rgba(x, y);
        let [r, g, b] = encode.apply([r, g, b]).map(|v| (v * 1023.0).round() as u16);
        [r, g, b, 3]
    })
}

/// The decode the protocol's description of PQ on BT.2020 gives the window's opaque 8-bit
/// buffer, built here apart from the app's plan.
pub(super) fn pq_decode() -> SurfaceDecode {
    let description = ImageDescription::parametric(ParametricParams {
        tf: Some(Tf::St2084Pq),
        primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
        ..Default::default()
    })
    .expect("a description");
    SurfaceDecode::from_state(&SurfaceColorState {
        description: Some(description),
        representation: Representation {
            alpha: AlphaMode::PremultipliedElectrical,
            ..Default::default()
        },
        format: BufferFormat::Unorm8Rgb,
    })
    .expect("a decode")
}

/// Maps the pattern window of `client`, untagged, and waits until a frame with it is on the
/// screen.
fn show_pattern_window(
    s: &mut Session,
    client: &mut TestClient,
) -> crate::testkit::client::ClientToplevel {
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    let queued = s.queued();
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::PatternIn(wl_shm::Format::Xrgb8888))
        .expect("the buffer commit");
    s.until(
        client,
        "a frame with the window is on the screen",
        |s, _| s.queued() > queued && !s.flip_pending(),
    );
    toplevel
}

/// The HDR10 pixel L3: untagged, then described as PQ on BT.2020 (a commit of the
/// description alone draws the window again).
#[test]
fn a_pq_window_on_an_hdr10_output_is_on_the_screen_as_the_reference_draws_it() {
    let env = GpuTestEnv::new(
        "a_pq_window_on_an_hdr10_output_is_on_the_screen_as_the_reference_draws_it",
    );
    let second = env.second_device();
    let mut s = Session::start_on(&["--tty-hdr", "on"], LIMITS, MODE);
    s.first_frame();
    assert_eq!(*s.app.kms.written(), hdr());
    let mut client = s.connect();
    let manager = client.bind_color_manager(2).expect("a color manager");
    let toplevel = show_pattern_window(&mut s, &mut client);
    let encode = *s.head().output.encode();
    assert!(encode.pq().is_some(), "the output encodes PQ");

    let untagged = window_on_screen(&mut s, &second);
    let want = expected(&encode, untagged.format, pattern_sample);
    if let Err(diff) = compare_10bit(&want, &untagged, 1) {
        panic!("untagged: {diff:?}");
    }

    let surface = client
        .get_color_surface(manager, toplevel)
        .expect("a color surface");
    let creator = client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
        ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
    ] {
        client.params(creator, request).expect("a request");
    }
    let description = client.create_from_params(creator).expect("a description");
    s.settle(&mut client);
    client
        .set_surface_description(surface, description, PERCEPTUAL)
        .expect("a set");
    let queued = s.queued();
    client.commit(toplevel).expect("the description alone");
    s.until(
        &mut client,
        "a frame of the window in color is on the screen",
        |s, _| s.queued() > queued && !s.flip_pending(),
    );

    let decode = pq_decode();
    let adapt = OutputAdapt::for_window(s.head().output.adapt_target(), [&decode]);
    let shown = window_on_screen(&mut s, &second);
    let want = expected(&encode, shown.format, |x, y| {
        adapt.apply(decode.apply(pattern_sample(x, y)))
    });
    let tol = PqTolerance {
        codes: 2,
        steps: 1.0,
        max_leaked_fraction: 0.15,
    };
    match compare_pq(&want, &shown, tol) {
        Ok(m) => println!(
            "PQ window ({:?}): {} of {} channels on the FP16 scene's leak, at most {:.2} of its bound",
            adapt.kind(),
            m.leaked,
            m.channels,
            m.largest_share
        ),
        Err(diff) => panic!("the PQ window ({:?}): {diff:?}", adapt.kind()),
    }
    drop(client);
    s.end();
    drop(second);
    env.finish();
}
