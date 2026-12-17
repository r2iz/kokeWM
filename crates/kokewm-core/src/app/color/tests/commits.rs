// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan 4.2's commit scenarios (PR-18; ADR-029 decisions 17, 18): a surface's image
//! description is double-buffered and applies with the commit that Smithay applies (past a
//! commit timer, with a synchronized subsurface's parent); the `SurfaceColorPlan` comes from
//! the applied (description, buffer format) and its `SurfaceColorRevision` moves only when
//! that pair changes. The set copies: destroying the description after it does not undo it
//! (CM:768-770); destroying the color object unsets at the next commit (CM:716-717). The
//! format never refuses a description (an 8-bit buffer takes PQ: CP-M5b-1, J-2544).

use std::time::Duration;

use koke_time::{Clock, MonoTime};
use smithay::backend::allocator::Fourcc;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use wayland_client::protocol::wl_shm;

use super::{bound, children, described, gamma22, pq, ready_identity, window_surface};
use crate::app::clock::MonotonicClock;
use crate::app::color::{SurfaceColorPlan, surface_color_plan};
use crate::testkit::client::{ClientImageDescription, ShmContents, TestClient};
use crate::testkit::fixture::Fixture;

const PERCEPTUAL: u32 = 0;
/// A frame of a 60 Hz output.
const FRAME_60: Duration = Duration::from_nanos(16_666_667);

/// The plan of `surface`: its description's identity, its format, its revision.
fn plan(surface: &WlSurface) -> Option<(Option<u64>, Option<Fourcc>, u64)> {
    surface_color_plan(surface).map(|p: SurfaceColorPlan| {
        (
            p.description.map(|d| d.wide_identity()),
            p.format.map(|f| f.fourcc),
            p.revision.get(),
        )
    })
}

/// A v2 client with a mapped toplevel and its color object, and the toplevel's server
/// surface.
fn colored() -> (
    Fixture,
    TestClient,
    crate::testkit::client::ClientColorManager,
    crate::testkit::client::ClientToplevel,
    crate::testkit::client::ClientColorSurface,
) {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 2);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let surface = client
        .get_color_surface(manager, toplevel)
        .expect("a surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    (fixture, client, manager, toplevel, surface)
}

/// A ready description of `client` and its identity.
fn ready(
    fixture: &mut Fixture,
    client: &mut TestClient,
    manager: crate::testkit::client::ClientColorManager,
    pq_not_gamma22: bool,
) -> (ClientImageDescription, u64) {
    let requests = if pq_not_gamma22 { pq() } else { gamma22() };
    let description = described(client, manager, &requests);
    fixture.roundtrip(client).expect("a roundtrip");
    let id = ready_identity(client, description).expect("ready");
    (description, id)
}

/// ADR-029 decision 17: the description applies with the commit, not with the set.
#[test]
fn the_description_applies_with_the_commit_not_before() {
    let (mut fixture, mut client, manager, toplevel, surface) = colored();
    let (description, id) = ready(&mut fixture, &mut client, manager, true);
    let server = window_surface(&fixture);
    client
        .set_surface_description(surface, description, PERCEPTUAL)
        .expect("a set");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(plan(&server), None, "no commit since the color object came");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (described_as, format, _) = plan(&server).expect("a plan");
    assert_eq!(described_as, Some(id));
    assert_eq!(format, Some(Fourcc::Argb8888), "the buffer it shows");
}

/// PR-18: the revision moves when the applied description or the buffer's format changes,
/// not when a commit applies the same pair again.
#[test]
fn the_revision_moves_only_when_the_description_or_format_changes() {
    let (mut fixture, mut client, manager, toplevel, surface) = colored();
    let (hdr, hdr_id) = ready(&mut fixture, &mut client, manager, true);
    let (sdr, sdr_id) = ready(&mut fixture, &mut client, manager, false);
    let server = window_surface(&fixture);
    client
        .set_surface_description(surface, hdr, PERCEPTUAL)
        .expect("a set");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (_, _, first) = plan(&server).expect("a plan");

    client.commit(toplevel).expect("a commit");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("the same format");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        plan(&server),
        Some((Some(hdr_id), Some(Fourcc::Argb8888), first))
    );

    client
        .set_surface_description(surface, sdr, PERCEPTUAL)
        .expect("a set");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        plan(&server),
        Some((Some(sdr_id), Some(Fourcc::Argb8888), first + 1))
    );

    client
        .attach_shm(toplevel, ShmContents::PatternIn(wl_shm::Format::Xrgb8888))
        .expect("another format");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        plan(&server),
        Some((Some(sdr_id), Some(Fourcc::Xrgb8888), first + 2))
    );

    client.unset_surface_description(surface).expect("an unset");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        plan(&server),
        Some((None, Some(Fourcc::Xrgb8888), first + 3))
    );
}

/// m5b-tables 2.4 #7 (CM:768-770, :1429-1431): the set copies; the description destroyed
/// before the commit still applies with it.
#[test]
fn a_description_destroyed_before_the_commit_still_applies() {
    let (mut fixture, mut client, manager, toplevel, surface) = colored();
    let (description, id) = ready(&mut fixture, &mut client, manager, true);
    let server = window_surface(&fixture);
    client
        .set_surface_description(surface, description, PERCEPTUAL)
        .expect("a set");
    client
        .destroy_image_description(description)
        .expect("a destroy");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(plan(&server).and_then(|(d, _, _)| d), Some(id));
}

/// CM:716-717: destroying the color object unsets the description, double-buffered: the
/// next commit applies it.
#[test]
fn destroying_the_color_surface_unsets_at_the_next_commit() {
    let (mut fixture, mut client, manager, toplevel, surface) = colored();
    let (description, id) = ready(&mut fixture, &mut client, manager, true);
    let server = window_surface(&fixture);
    client
        .set_surface_description(surface, description, PERCEPTUAL)
        .expect("a set");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.destroy_color_surface(surface).expect("a destroy");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(plan(&server).and_then(|(d, _, _)| d), Some(id), "not yet");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(plan(&server).map(|(d, _, _)| d), Some(None));
}

/// m5b-plan 4.2: a commit held for its time (PQ) and a later one behind it (gamma22) apply
/// in order when the first's time comes; until then the surface keeps what it had.
#[test]
fn a_held_commit_and_a_later_one_apply_in_order() {
    let (mut fixture, mut client, manager, toplevel, surface) = colored();
    let output = fixture.output_id();
    client
        .create_commit_timer(toplevel)
        .expect("a commit timer");
    let (hdr, _) = ready(&mut fixture, &mut client, manager, true);
    let (sdr, sdr_id) = ready(&mut fixture, &mut client, manager, false);
    let server = window_surface(&fixture);
    let t0: MonoTime = MonotonicClock.now();
    let at = t0.checked_add(Duration::from_millis(50)).expect("a time");
    client
        .set_surface_description(surface, hdr, PERCEPTUAL)
        .expect("a set");
    client
        .set_commit_timestamp(toplevel, at.since_origin())
        .expect("a timestamp");
    client.commit(toplevel).expect("the held commit");
    client
        .set_surface_description(surface, sdr, PERCEPTUAL)
        .expect("a set");
    client.commit(toplevel).expect("the commit behind it");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(plan(&server), None, "both are held");

    let in_time =
        MonoTime::from_since_origin(at.since_origin() - (FRAME_60 - Duration::from_millis(1)));
    fixture
        .state_mut()
        .send_frame_callbacks(output, in_time, Some(FRAME_60));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (described_as, _, revision) = plan(&server).expect("a plan");
    assert_eq!(described_as, Some(sdr_id), "the later one is current");
    assert_eq!(revision, 2, "each applied in turn");
}

/// m5b-plan 4.2: a synchronized subsurface's description applies with its parent's commit.
#[test]
fn a_synchronized_subsurface_applies_with_its_parent() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 3);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let subsurface = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("a buffer");
    client.commit(toplevel).expect("the parent takes it");
    client.set_subsurface_sync(subsurface, true).expect("sync");
    let color = client
        .get_color_surface(manager, subsurface)
        .expect("a surface");
    let (description, id) = ready(&mut fixture, &mut client, manager, true);
    let server = children(&window_surface(&fixture))
        .pop()
        .expect("the subsurface");
    client
        .set_surface_description(color, description, PERCEPTUAL)
        .expect("a set");
    client.commit_surface(subsurface).expect("its own commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(plan(&server), None, "held for the parent");
    client.commit(toplevel).expect("the parent's commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(plan(&server).and_then(|(d, _, _)| d), Some(id));
}

/// m5b-plan 4.2: a commit of metadata only keeps the buffer's format; a null attach drops it.
#[test]
fn a_commit_without_a_buffer_keeps_the_format_and_a_null_attach_drops_it() {
    let (mut fixture, mut client, manager, toplevel, surface) = colored();
    let (description, id) = ready(&mut fixture, &mut client, manager, false);
    let server = window_surface(&fixture);
    client
        .set_surface_description(surface, description, PERCEPTUAL)
        .expect("a set");
    client.commit(toplevel).expect("metadata only");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (_, format, revision) = plan(&server).expect("a plan");
    assert_eq!(format, Some(Fourcc::Argb8888));
    client.unmap(toplevel).expect("a null attach");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(plan(&server), Some((Some(id), None, revision + 1)));
}

/// CP-M5b-1 (J-2544): the format never refuses a description: an 8-bit XRGB buffer takes
/// PQ on BT.2020, as Mesa's WSI may send it.
#[test]
fn an_8_bit_buffer_takes_a_pq_description() {
    let (mut fixture, mut client, manager, toplevel, surface) = colored();
    let (description, id) = ready(&mut fixture, &mut client, manager, true);
    let server = window_surface(&fixture);
    client
        .set_surface_description(surface, description, PERCEPTUAL)
        .expect("a set");
    client
        .attach_shm(toplevel, ShmContents::PatternIn(wl_shm::Format::Xrgb8888))
        .expect("an 8-bit buffer");
    fixture.roundtrip(&mut client).expect("taken");
    assert_eq!(
        plan(&server).map(|(d, f, _)| (d, f)),
        Some((Some(id), Some(Fourcc::Xrgb8888)))
    );
}

/// m5b-plan W1 (ADR-029 decisions 9 and 28): each plan has the decode of its pair, made
/// with it: PQ on BT.2020 in an 8-bit buffer reads as PQ, not the identity; gamma22 on
/// sRGB's primaries is the identity; with no buffer nothing is decoded (the surface shows
/// nothing to draw).
#[test]
fn each_plan_has_the_decode_of_its_pair() {
    let (mut fixture, mut client, manager, toplevel, surface) = colored();
    let server = window_surface(&fixture);
    let (pq_description, _) = ready(&mut fixture, &mut client, manager, true);
    client
        .set_surface_description(surface, pq_description, PERCEPTUAL)
        .expect("a set");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let decode = surface_color_plan(&server)
        .and_then(|p| p.decode)
        .expect("a decode");
    assert_eq!(decode.tf(), koke_color::Tf::St2084Pq);
    assert!(!decode.is_identity());
    assert_eq!(decode.format(), koke_color::BufferFormat::Unorm8Rgb);

    let (sdr_description, _) = ready(&mut fixture, &mut client, manager, false);
    client
        .set_surface_description(surface, sdr_description, PERCEPTUAL)
        .expect("a set");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let decode = surface_color_plan(&server)
        .and_then(|p| p.decode)
        .expect("a decode");
    assert!(decode.is_identity(), "{decode:?}");

    client.unmap(toplevel).expect("a null attach");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let plan = surface_color_plan(&server).expect("a plan");
    assert!(plan.decode.is_none(), "no buffer: nothing to decode");
}

#[test]
fn auto_hdr_requires_the_foreground_fullscreen_buffers_applied_decode() {
    let (mut f, mut c, manager, top, surface) = colored();
    let output = f.output_ids()[0];
    let (hdr, _) = ready(&mut f, &mut c, manager, true);
    c.set_fullscreen(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    c.set_surface_description(surface, hdr, PERCEPTUAL).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert_eq!(f.state().fullscreen_hdr_owner(output), None);
    c.commit(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert!(f.state().fullscreen_hdr_owner(output).is_some());
    c.unset_surface_description(surface).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert!(f.state().fullscreen_hdr_owner(output).is_some());
    c.commit(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert_eq!(f.state().fullscreen_hdr_owner(output), None);
    c.set_surface_description(surface, hdr, PERCEPTUAL).unwrap();
    c.commit(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert!(f.state().fullscreen_hdr_owner(output).is_some());
    let other = f.map_toplevel(&mut c).unwrap();
    assert_eq!(f.state().fullscreen_hdr_owner(output), None);
    c.destroy_toplevel(other).unwrap();
    f.roundtrip(&mut c).unwrap();
    c.unset_fullscreen(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert_eq!(f.state().fullscreen_hdr_owner(output), None);
}
