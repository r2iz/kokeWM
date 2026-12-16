// SPDX-License-Identifier: GPL-3.0-or-later
//! color-management-v1 on a real start of kokewm (m5b-plan 6.1's smoke; CP-M5b-1's H3-1,
//! J-2520): a client of the nested kokewm sees the `wp_color_manager_v1` global at version
//! 3, binds it at versions 1, 2 and 3, and is told each version's offers (m5b-tables 1.2,
//! written here from the table's numbers, apart from kokeWM's own tables); a parametric
//! description it makes is ready with its version's identity event (`ready` of 32 bits at
//! version 1, `ready2` of 64 from 2; m5b-tables 1.3). The headless fixture's L2 checks the
//! same against the code's tables; this checks that the started compositor serves them.
//!
//! color-representation-v1 likewise (m5b-plan 6.1's full tier, Q5; J-2640): the client sees
//! `wp_color_representation_manager_v1` at version 1 and is told every alpha mode and the
//! seven pairs of coefficients and range (m5b-tables 2.5, by the XML's numbers), and a
//! commit of a YCbCr matrix on its RGB buffer ends it with `pixel_format`.

use std::time::Duration;

use koke_color::{BufferFormat, ImageDescription, NamedPrimaries, SurfaceColorState, Tf};
use koke_ipc::{ErrorCode, Request, Response, reply};
use kokewm_core::testkit::client::{
    ClientColorManager, ClientImageDescription, ClientToplevel, ColorManagerEvent,
    ImageDescriptionEvent, InformationEvent, OutputColorEvent, ParamsRequest, RepresentationOffer,
    ShmContents, TestClient,
};
use wayland_client::protocol::wl_shm;

use crate::artifacts::Artifacts;
use crate::color_reference::{self as reference, WindowColor, await_shown, opaque_pattern_texel};
use crate::deadline::poll;
use crate::headless::ask;
use crate::image::RgbImage;
use crate::nested_session::{Host, NestedSession};
use crate::pattern_window;
use crate::sway::HostRenderer;

const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);
/// The XML's numbers: render intent perceptual, transfer functions st2084_pq and gamma22,
/// primaries bt2020.
const PERCEPTUAL: u32 = 0;
const PQ: u32 = 11;
const GAMMA22: u32 = 2;
const BT2020: u32 = 6;
/// How long the screen is watched for what must not change.
const WAITING: Duration = Duration::from_millis(500);

/// What m5b-tables 1.2 tells a manager bound at `version`, by the XML's numbers, in the
/// order of the table's rows (kokeWM sends each kind in the order of its values).
fn told(version: u32) -> Vec<ColorManagerEvent> {
    use ColorManagerEvent::{Done, Feature, Intent, PrimariesNamed, TfNamed};
    // perceptual
    let mut told = vec![Intent(0)];
    // parametric, set_primaries, set_luminances, set_mastering_display_primaries,
    // extended_target_volume, windows_scrgb; windows_bt2100 from 3
    told.extend([1, 2, 4, 5, 6, 7].map(Feature));
    if version >= 3 {
        told.push(Feature(8));
    }
    // bt1886, gamma22, ext_linear; srgb at 1 only; st2084_pq; compound_power_2_4 from 2
    told.extend([1, 2, 5].map(TfNamed));
    if version == 1 {
        told.push(TfNamed(9));
    }
    told.push(TfNamed(11));
    if version >= 2 {
        told.push(TfNamed(14));
    }
    // srgb, bt2020, dci_p3, display_p3
    told.extend([1, 6, 8, 9].map(PrimariesNamed));
    told.push(Done);
    told
}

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

#[test]
fn nested_color_manager_versions() {
    let s = NestedSession::start(
        Artifacts::new("nested_color_manager_versions"),
        Host::full_hd(HostRenderer::Vulkan, 1.0),
        &[],
    );
    let mut client = s.kokewm.connect();
    assert_eq!(
        client.color_manager_global_version(),
        Some(3),
        "the wp_color_manager_v1 global"
    );
    for version in 1..=3 {
        let manager = client.bind_color_manager(version).expect("a manager");
        until(&mut client, "the offers", |c| {
            c.color_manager_events(manager).last() == Some(&ColorManagerEvent::Done)
        });
        assert_eq!(
            client.color_manager_events(manager),
            told(version),
            "v{version}"
        );
        // st2084_pq on bt2020: HDR10, as mpv and Mesa's WSI describe it.
        let creator = client.create_params(manager).expect("a creator");
        for request in [ParamsRequest::TfNamed(11), ParamsRequest::PrimariesNamed(6)] {
            client.params(creator, request).expect("a request");
        }
        let description = client.create_from_params(creator).expect("a description");
        until(&mut client, "the description", |c| {
            !c.image_description_events(description).is_empty()
        });
        match client.image_description_events(description) {
            [ImageDescriptionEvent::Ready(id)] if version == 1 => assert_ne!(*id, 0),
            [ImageDescriptionEvent::Ready2(id)] if version > 1 => assert_ne!(*id, 0),
            other => panic!("v{version}: {other:?}"),
        }
    }
}

#[test]
fn nested_color_representation_errors() {
    use RepresentationOffer::{AlphaMode, CoefficientsAndRange, Done};

    let s = NestedSession::start(
        Artifacts::new("nested_color_representation_errors"),
        Host::full_hd(HostRenderer::Vulkan, 1.0),
        &[],
    );
    let mut client = s.kokewm.connect();
    assert_eq!(
        client.color_representation_global_version(),
        Some(1),
        "the wp_color_representation_manager_v1 global"
    );
    let manager = client.bind_color_representation(1).expect("a manager");
    until(&mut client, "the offers", |c| {
        c.representation_offers(manager).last() == Some(&Done)
    });
    // premultiplied_electrical, premultiplied_optical, straight; then (identity, full),
    // (bt709, full), (bt709, limited), (bt601, full), (bt601, limited), (bt2020, full),
    // (bt2020, limited).
    let mut offers: Vec<RepresentationOffer> = [0, 1, 2].map(AlphaMode).to_vec();
    offers.extend(
        [(1, 1), (2, 1), (2, 2), (4, 1), (4, 2), (6, 1), (6, 2)]
            .map(|(coefficients, range)| CoefficientsAndRange(coefficients, range)),
    );
    offers.push(Done);
    assert_eq!(client.representation_offers(manager), offers);

    let toplevel = client.create_toplevel().expect("a toplevel");
    until(&mut client, "the configure", |c| c.is_configured(toplevel));
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: 64,
                height: 48,
            },
        )
        .expect("an RGB buffer");
    let object = client
        .get_representation(manager, toplevel)
        .expect("an object");
    // bt709, limited
    client
        .set_coefficients_and_range(object, 2u32, 2u32)
        .expect("a set");
    client
        .commit(toplevel)
        .expect("a commit of the metadata alone");
    let ended = poll(TIMEOUT, POLL, || client.roundtrip_blocking().err());
    // The protocol error comes as the connection's error or as the dispatch's.
    let error = format!("{:?}", ended.expect("the commit ends the client"));
    assert!(
        error.contains("ProtocolError")
            && error.contains("object_interface: \"wp_color_representation_surface_v1\"")
            && error.contains("code: 3,"),
        "not the pixel_format error: {error}"
    );
}

/// A ready description of the transfer function of number `tf` on the primaries of number
/// `primaries` (the XML's numbers), made by `manager`.
fn described(
    client: &mut TestClient,
    manager: ClientColorManager,
    tf: u32,
    primaries: u32,
) -> ClientImageDescription {
    let creator = client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(tf),
        ParamsRequest::PrimariesNamed(primaries),
    ] {
        client.params(creator, request).expect("a request");
    }
    let description = client.create_from_params(creator).expect("a description");
    until(client, "the description", |c| {
        !c.image_description_events(description).is_empty()
    });
    assert!(
        matches!(
            client.image_description_events(description),
            [ImageDescriptionEvent::Ready2(_)]
        ),
        "{:?}",
        client.image_description_events(description)
    );
    description
}

/// A mapped toplevel of `client` showing `contents` at buffer scale 1, after its first
/// frame callback.
fn mapped(client: &mut TestClient, contents: ShmContents) -> ClientToplevel {
    let toplevel = client.create_toplevel().expect("a toplevel");
    until(client, "the configure", |c| c.is_configured(toplevel));
    client
        .ack_configure_and_attach_shm(toplevel, contents)
        .expect("the first buffer");
    framed(client, toplevel);
    toplevel
}

/// Requests a frame callback of `toplevel` and waits until it is done.
fn framed(client: &mut TestClient, toplevel: ClientToplevel) {
    let before = client.frames_done(toplevel);
    client.request_frame(toplevel).expect("a frame request");
    until(client, "a frame callback", |c| {
        c.frames_done(toplevel) > before
    });
}

/// The picture of the 64x48 opaque pattern shown through `window`'s color.
fn pattern_through(window: &WindowColor) -> RgbImage {
    let (w, h) = pattern_window::BUFFER;
    RgbImage::from_fn(w, h, |x, y| window.shown(opaque_pattern_texel(x, y)))
}

/// The color state of an 8-bit RGB surface in `description` (untagged: `None`).
fn rgb8_in(description: Option<ImageDescription>) -> SurfaceColorState {
    SurfaceColorState {
        description,
        ..SurfaceColorState::untagged(BufferFormat::Unorm8Rgb)
    }
}

/// m5b-plan 6.1's smoke (W1 on a real start): a window of the opaque 8-bit pattern shows its
/// codes as they are untagged; tagged st2084_pq on BT.2020 by a commit of the description
/// alone, it shows what the CPU reference decodes, curves toward SDR white (its headroom is
/// PQ's) and encodes, within a code, and nothing beside it.
#[test]
fn nested_color_surface_pq() {
    let mut s = NestedSession::start(
        Artifacts::new("nested_color_surface_pq"),
        Host::full_hd(HostRenderer::Vulkan, 1.0),
        &[],
    );
    let mut client = s.kokewm.connect();
    let manager = client.bind_color_manager(2).expect("a manager");
    let toplevel = mapped(
        &mut client,
        ShmContents::PatternIn(wl_shm::Format::Xrgb8888),
    );
    assert_eq!(client.output_scale(), Some(1), "the window at scale 1");
    let untagged = WindowColor::of(&rgb8_in(None));
    assert!(untagged.adapt().is_none());
    await_shown(
        &s.sway,
        &s.artifacts,
        "untagged",
        &pattern_through(&untagged),
        0,
    );

    let color = client
        .get_color_surface(manager, toplevel)
        .expect("a color object");
    let pq = described(&mut client, manager, PQ, BT2020);
    client
        .set_surface_description(color, pq, PERCEPTUAL)
        .expect("a set");
    client.commit(toplevel).expect("the description alone");
    client.roundtrip_blocking().expect("the commit");
    let window = WindowColor::of(&rgb8_in(Some(reference::described(
        Tf::St2084Pq,
        NamedPrimaries::Bt2020,
    ))));
    assert!(window.is_hdr(), "a PQ window is curved toward SDR white");
    await_shown(&s.sway, &s.artifacts, "pq", &pattern_through(&window), 1);
    framed(&mut client, toplevel);

    drop(client);
    s.close_from_host();
}

/// The subsurface of [`nested_color_commit_sequences`]: opaque white, beside the window's
/// 64x48 buffer.
const SUB_AT: (u32, u32) = (64, 0);
const SUB_SIZE: (u32, u32) = (32, 24);

/// The picture of the pattern window with its white subsurface at [`SUB_AT`], through
/// `window`'s color (its first surface the pattern's, its second the subsurface's).
fn with_subsurface(window: &WindowColor) -> RgbImage {
    let (w, h) = pattern_window::BUFFER;
    RgbImage::from_fn(w + SUB_SIZE.0, h, |x, y| {
        if x < w {
            window.shown(opaque_pattern_texel(x, y))
        } else if y < SUB_SIZE.1 {
            window.shown_of(1, [1.0; 4])
        } else {
            pattern_window::BACKGROUND
        }
    })
}

/// m5b-plan 4.2's commit sequences on a real start (6.1's full tier): what the screen shows
/// after each, against the CPU reference within a code, and nothing beside the window.
///
/// - A new buffer and a PQ description in one commit show together, the frame callback is
///   done and the old buffer released as for an untagged window.
/// - A description destroyed after its set and before the commit still applies (the surface
///   keeps the record), by a commit of the metadata alone (gamma22 on BT.2020).
/// - A synchronized subsurface's new description waits for its parent's commit: the screen
///   keeps the untagged subsurface until then, and the window is then adapted as one (PQ's
///   curve over both surfaces).
/// - Destroying the color objects untags both surfaces at their next commits: the pattern's
///   codes again.
#[test]
fn nested_color_commit_sequences() {
    let artifacts = Artifacts::new("nested_color_commit_sequences");
    let mut s = NestedSession::start(artifacts, Host::full_hd(HostRenderer::Vulkan, 1.0), &[]);
    let mut client = s.kokewm.connect();
    let manager = client.bind_color_manager(2).expect("a manager");
    let pattern = ShmContents::PatternIn(wl_shm::Format::Xrgb8888);
    let toplevel = mapped(&mut client, pattern);
    let untagged = WindowColor::of(&rgb8_in(None));
    await_shown(
        &s.sway,
        &s.artifacts,
        "untagged",
        &pattern_through(&untagged),
        0,
    );
    let pq_state = rgb8_in(Some(reference::described(
        Tf::St2084Pq,
        NamedPrimaries::Bt2020,
    )));
    let gamma22_state = rgb8_in(Some(reference::described(
        Tf::Gamma22,
        NamedPrimaries::Bt2020,
    )));

    // A buffer and a description in one commit.
    let old = client.shm_buffer(toplevel).expect("the first buffer");
    let color = client
        .get_color_surface(manager, toplevel)
        .expect("a color object");
    let pq = described(&mut client, manager, PQ, BT2020);
    client
        .set_surface_description(color, pq, PERCEPTUAL)
        .expect("a set");
    client.attach_shm(toplevel, pattern).expect("a new buffer");
    client.roundtrip_blocking().expect("the commit");
    await_shown(
        &s.sway,
        &s.artifacts,
        "buffer and pq",
        &pattern_through(&WindowColor::of(&pq_state)),
        1,
    );
    framed(&mut client, toplevel);
    until(&mut client, "the old buffer's release", |c| {
        c.is_released(old)
    });

    // The description destroyed before the commit of the metadata alone.
    let gamma22 = described(&mut client, manager, GAMMA22, BT2020);
    client
        .set_surface_description(color, gamma22, PERCEPTUAL)
        .expect("a set");
    client
        .destroy_image_description(gamma22)
        .expect("destroyed");
    client.commit(toplevel).expect("the metadata alone");
    client.roundtrip_blocking().expect("the commit");
    let gamma22_window = WindowColor::of(&gamma22_state);
    await_shown(
        &s.sway,
        &s.artifacts,
        "gamma22 alone",
        &pattern_through(&gamma22_window),
        1,
    );

    // A synchronized subsurface, untagged and then tagged with its parent's commit.
    let sub = client
        .create_subsurface(toplevel, (SUB_AT.0 as i32, SUB_AT.1 as i32))
        .expect("a subsurface");
    client.set_subsurface_sync(sub, true).expect("synchronized");
    client
        .attach_subsurface_shm(
            sub,
            ShmContents::White {
                width: SUB_SIZE.0 as i32,
                height: SUB_SIZE.1 as i32,
            },
        )
        .expect("the subsurface's buffer");
    client.commit(toplevel).expect("the parent applies it");
    client.roundtrip_blocking().expect("the commit");
    let untagged_sub = rgb8_in(None);
    let before = WindowColor::of_surfaces(&[gamma22_state, untagged_sub]);
    await_shown(
        &s.sway,
        &s.artifacts,
        "untagged subsurface",
        &with_subsurface(&before),
        1,
    );
    let sub_color = client
        .get_color_surface(manager, sub)
        .expect("the subsurface's color object");
    client
        .set_surface_description(sub_color, pq, PERCEPTUAL)
        .expect("a set");
    client.commit_surface(sub).expect("the subsurface's commit");
    client.roundtrip_blocking().expect("a round trip");
    // A frame callback would commit the parent: the screen is watched for a while instead.
    let changed = poll(WAITING, POLL, || {
        let screen = crate::screen::capture(&s.sway);
        let shows = reference::Shows::of(&screen, &with_subsurface(&before), (0, 0));
        (!shows.within(1)).then_some(shows)
    });
    assert_eq!(
        changed, None,
        "a synchronized subsurface's description waits for its parent's commit"
    );
    client.commit(toplevel).expect("the parent's commit");
    client.roundtrip_blocking().expect("the commit");
    let after = WindowColor::of_surfaces(&[gamma22_state, pq_state]);
    assert!(after.is_hdr(), "the window is curved as one");
    await_shown(
        &s.sway,
        &s.artifacts,
        "pq subsurface",
        &with_subsurface(&after),
        1,
    );

    // Untagged again.
    client.destroy_color_surface(sub_color).expect("destroyed");
    client.commit_surface(sub).expect("the subsurface's commit");
    client.destroy_color_surface(color).expect("destroyed");
    client.commit(toplevel).expect("the parent's commit");
    client.roundtrip_blocking().expect("the commit");
    let untagged_both = WindowColor::of_surfaces(&[rgb8_in(None), rgb8_in(None)]);
    await_shown(
        &s.sway,
        &s.artifacts,
        "untagged again",
        &with_subsurface(&untagged_both),
        0,
    );

    drop(client);
    s.close_from_host();
}

/// What the information of `description` tells, once it is done.
fn information(
    client: &mut TestClient,
    description: ClientImageDescription,
) -> Vec<InformationEvent> {
    let information = client
        .get_information(description)
        .expect("its information");
    until(client, "the information", |c| {
        c.information_events(information).last() == Some(&InformationEvent::Done)
    });
    client.information_events(information).to_vec()
}

/// The color kokewm says `output` shows (`output color`).
fn output_color(s: &NestedSession, output: &str) -> reply::OutputColor {
    let response = ask(
        &s.sway,
        &s.kokewm,
        &Request::OutputColor {
            output: output.to_owned(),
        },
    );
    let Response::Ok(payload) = response else {
        panic!("output color: {response:?}");
    };
    reply::decode(payload).expect("an output color")
}

/// m5b-plan 6.1's `nested_color_output_switch` on the nested output, which has no HDR (its
/// host window takes no color: J-2945): kokewm refuses `hdr on` and `hdr toggle` as
/// unsupported, and its color clients are told nothing: no `image_description_changed` after
/// the refusals and the frames that follow, the output's description tells what it told
/// before (SDR: gamma22), as does `output color`, and the screen keeps the window's codes.
/// The switch itself, with its events after the first frame of the new color is shown, is the
/// TTY's on the fake KMS device with the real GPU (`app::tty::gpu_tests::hdr_changes`:
/// `color_clients_are_told_a_new_color_once_its_first_frame_was_shown`).
#[test]
fn nested_color_output_switch() {
    let mut s = NestedSession::start(
        Artifacts::new("nested_color_output_switch"),
        Host::full_hd(HostRenderer::Vulkan, 1.0),
        &[],
    );
    let mut client = s.kokewm.connect();
    let manager = client.bind_color_manager(2).expect("a manager");
    let toplevel = mapped(
        &mut client,
        ShmContents::PatternIn(wl_shm::Format::Xrgb8888),
    );
    let untagged = pattern_through(&WindowColor::of(&rgb8_in(None)));
    await_shown(&s.sway, &s.artifacts, "untagged", &untagged, 0);
    let color_output = client.get_color_output(manager, 0).expect("a color output");
    let description = client
        .get_color_output_description(color_output)
        .expect("its description");
    until(&mut client, "the output's description", |c| {
        !c.image_description_events(description).is_empty()
    });
    let told = information(&mut client, description);
    assert!(
        told.contains(&InformationEvent::TfNamed(GAMMA22)),
        "{told:?}"
    );

    let status = ask(&s.sway, &s.kokewm, &Request::OutputStatus);
    let Response::Ok(payload) = status else {
        panic!("the status was refused: {status:?}");
    };
    let status = reply::decode::<reply::OutputStatuses>(payload).expect("the status");
    let name = status.outputs[0].name.clone();
    let before = output_color(&s, &name);
    assert_eq!(before.tf, "gamma22", "{before:?}");

    client.take_output_color_log();
    for request in [
        Request::OutputHdr {
            output: name.clone(),
            on: true,
            sdr_white: None,
            peak: None,
            min: None,
            save: false,
        },
        Request::OutputHdrToggle {
            output: name.clone(),
            sdr_white: None,
            peak: None,
            min: None,
            save: false,
        },
    ] {
        let refused = ask(&s.sway, &s.kokewm, &request);
        assert!(
            matches!(
                &refused,
                Response::Error {
                    code: ErrorCode::Unsupported,
                    ..
                }
            ),
            "{request:?}: {refused:?}"
        );
    }
    for _ in 0..3 {
        framed(&mut client, toplevel);
    }
    assert!(
        !client
            .output_color_log()
            .iter()
            .any(|e| matches!(e, OutputColorEvent::Changed(_))),
        "{:?}",
        client.output_color_log()
    );
    let again = client
        .get_color_output_description(color_output)
        .expect("its description again");
    until(&mut client, "the output's description again", |c| {
        !c.image_description_events(again).is_empty()
    });
    assert_eq!(information(&mut client, again), told);
    assert_eq!(output_color(&s, &name), before);
    await_shown(&s.sway, &s.artifacts, "after the refusals", &untagged, 0);

    drop(client);
    s.close_from_host();
}
