// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m5b-plan W3, 4.11; ADR-029 decision 25): the tone of a capture of a source that shows
//! HDR. An HDR output's captures are clipped as in M3 until an HDR window shows there, tone
//! mapped while it does and for the hold after, and drawn whole when their tone changes; the
//! loop wakes when a hold ends. A frame is counted `hdr_tonemapped`, or `hdr_clipped` (and the
//! session warns once) only while the source shows content beyond SDR white outside HDR
//! windows. A window's captures follow what the window shows. An HDR window that opaque
//! windows in front of it cover whole does not show.

use std::time::Duration;

use koke_render::EncodeDamage;
use koke_time::Clock as _;
use tracing::Level;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use super::{capturing, rect, settle, window_and_lister};
use crate::app::clock::MonotonicClock;
use crate::app::policy::bridge::Effect;
use crate::output::capture::{CaptureEncode, CaptureTone};
use crate::testkit::client::{
    ClientCapture, ClientCaptureFrame, ClientToplevel, ParamsRequest, ShmContents, TestClient,
};
use crate::testkit::fake_capture::FakeCaptureDrawer;
use crate::testkit::fixture::Fixture;
use crate::testkit::log_capture::capture as logged;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The tests' hold: short, so that they wait for its end.
const HOLD: Duration = Duration::from_millis(100);
const PERCEPTUAL: u32 = 0;
/// The fixture's output's mode.
const MODE: (i32, i32) = (1280, 800);
const FULL: [(i32, i32, i32, i32); 1] = [(0, 0, 1280, 800)];

/// PQ on BT.2020: an HDR window's.
fn pq() -> [ParamsRequest; 2] {
    [
        ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
        ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
    ]
}

/// gamma22 on BT.2020: managed, its headroom SDR white's.
fn wide_sdr() -> [ParamsRequest; 2] {
    [
        ParamsRequest::TfNamed(TransferFunction::Gamma22.into()),
        ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
    ]
}

/// Describes `toplevel` of `client` (bound to the color manager) with `requests` from its
/// next commit on, and commits.
fn describe(
    fixture: &mut Fixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    requests: &[ParamsRequest],
) {
    let manager = client.bind_color_manager(2).unwrap();
    fixture.roundtrip(client).unwrap();
    let surface = client.get_color_surface(manager, toplevel).unwrap();
    let creator = client.create_params(manager).unwrap();
    for &request in requests {
        client.params(creator, request).unwrap();
    }
    let description = client.create_from_params(creator).unwrap();
    fixture.roundtrip(client).unwrap();
    client
        .set_surface_description(surface, description, PERCEPTUAL)
        .unwrap();
    client.commit(toplevel).unwrap();
    fixture.roundtrip(client).unwrap();
}

/// A client with a window mapped, of the description `requests` if any.
fn window(
    fixture: &mut Fixture,
    requests: Option<&[ParamsRequest]>,
) -> (TestClient, ClientToplevel) {
    let mut client = fixture.connect().unwrap();
    let contents = ShmContents::White {
        width: 64,
        height: 48,
    };
    let toplevel = fixture
        .map_toplevel_with(&mut client, contents, |_, _| Ok(()))
        .unwrap();
    if let Some(requests) = requests {
        describe(fixture, &mut client, toplevel, requests);
    }
    (client, toplevel)
}

/// A client with a 256x192 white SDR window mapped (opaque all over if `opaque`, by its
/// opaque region), its frame moved to (`x`, `y`) in front of the others.
fn cover(fixture: &mut Fixture, opaque: bool, (x, y): (f64, f64)) -> (TestClient, WindowId) {
    let mut client = fixture.connect().unwrap();
    let contents = ShmContents::White {
        width: 256,
        height: 192,
    };
    fixture
        .map_toplevel_with(&mut client, contents, |client, toplevel| {
            if opaque {
                client.set_opaque_region(toplevel, [0, 0, 256, 192], &[])?;
            }
            Ok(())
        })
        .unwrap();
    settle(fixture, &mut [&mut client]);
    let id = newest_window(fixture);
    move_in_front(fixture, id, (x, y));
    (client, id)
}

/// The window mapped last.
fn newest_window(fixture: &Fixture) -> WindowId {
    fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .last()
        .expect("a window")
}

/// Moves window `id`'s frame to (`x`, `y`) (its size kept) and puts it in front.
fn move_in_front(fixture: &mut Fixture, id: WindowId, (x, y): (f64, f64)) {
    let rest = fixture
        .state()
        .windows()
        .world()
        .windows
        .iter()
        .find(|w| w.id == id)
        .expect("a mapped window")
        .rect;
    let to = koke_geom::Rect::new(koke_geom::Point::new(x, y), rest.size()).unwrap();
    let state = fixture.state_mut();
    state.apply_effect(Effect::Wm(WmOp::Place(id, to)));
    state.apply_effect(Effect::Wm(WmOp::Raise(id)));
}

/// A fixture whose captures hold their tone for [`HOLD`], and a drawer of an HDR output's
/// scene.
fn hdr_output() -> (Fixture, FakeCaptureDrawer) {
    let mut fixture = Fixture::new().unwrap();
    fixture.state_mut().set_capture_tone_hold(HOLD);
    let mut drawer = FakeCaptureDrawer::new();
    drawer.set_hdr(true);
    (fixture, drawer)
}

/// The captures the fixture's output's next frame carries.
fn next_captures(fixture: &mut Fixture) -> Vec<CaptureEncode> {
    let id = fixture.output_id();
    fixture.state_mut().scene_for(id).captures
}

/// The tones of `captures`.
fn tones(captures: &[CaptureEncode]) -> Vec<CaptureTone> {
    captures.iter().map(|c| c.tone).collect()
}

/// Draws `captures` (something changed at the top left) and completes them; the clients
/// take what was delivered.
fn deliver(
    fixture: &mut Fixture,
    drawer: &mut FakeCaptureDrawer,
    captures: Vec<CaptureEncode>,
    clients: &mut [&mut TestClient],
) {
    drawer.frame(EncodeDamage::Partial(vec![rect(0, 0, 10, 10)]));
    assert_eq!(drawer.draw(captures), 1, "drawn");
    drawer.complete();
    settle(fixture, clients);
}

/// The next frame of `capture`, of the fixture's output's mode.
fn next_frame(
    fixture: &mut Fixture,
    grim: &mut TestClient,
    capture: ClientCapture,
) -> ClientCaptureFrame {
    let frame = grim.capture_frame(capture, MODE.0, MODE.1).unwrap();
    settle(fixture, &mut [grim]);
    frame
}

/// The counts of the fixture's only session: (`hdr_clipped`, `hdr_tonemapped`).
fn counts(fixture: &mut Fixture) -> (u64, u64) {
    let sessions = fixture.state_mut().capture_sessions();
    assert_eq!(sessions.len(), 1, "one session");
    (sessions[0].hdr_clipped, sessions[0].hdr_tonemapped)
}

/// Waits until the hold that ends next has ended and wakes the loop, as a backend does at
/// the capture deadline.
fn wait_for_the_hold(fixture: &mut Fixture) {
    let deadline = fixture
        .state()
        .capture_deadline()
        .expect("the loop wakes when the hold ends");
    let now = MonotonicClock.now();
    std::thread::sleep(deadline.saturating_duration_since(now) + Duration::from_millis(5));
    fixture.state_mut().capture_deadline_passed();
}

/// 4.11: an HDR output's captures are clipped as in M3 while it shows SDR windows only (no
/// count, no WARN), tone mapped as soon as an HDR window shows there, drawn whole then, and
/// counted `hdr_tonemapped`; a later frame of the same tone draws what changed.
#[test]
fn an_hdr_window_tone_maps_the_outputs_captures_at_once_and_whole() {
    let (mut fixture, mut drawer) = hdr_output();
    let (_sdr_app, _) = window(&mut fixture, None);
    let (mut grim, capture, first) = capturing(&mut fixture);
    let captures = next_captures(&mut fixture);
    assert_eq!(tones(&captures), [CaptureTone::Clip], "M3's clip");
    let ((), log) = logged(|| deliver(&mut fixture, &mut drawer, captures, &mut [&mut grim]));
    assert!(log.at_or_above(Level::WARN).is_empty(), "{log:?}");
    assert_eq!(counts(&mut fixture), (0, 0), "nothing beyond SDR white");
    grim.destroy_capture_frame(first);

    let (mut hdr_app, _) = window(&mut fixture, Some(&pq()));
    let second = next_frame(&mut fixture, &mut grim, capture);
    let captures = next_captures(&mut fixture);
    assert_eq!(tones(&captures), [CaptureTone::ToneMapped], "at once");
    assert_eq!(
        captures[0].since, None,
        "drawn whole: the buffer holds the clip"
    );
    deliver(
        &mut fixture,
        &mut drawer,
        captures,
        &mut [&mut grim, &mut hdr_app],
    );
    assert_eq!(grim.capture_frame_told(second).unwrap().damage, FULL);
    assert_eq!(counts(&mut fixture), (0, 1));
    grim.destroy_capture_frame(second);

    let third = next_frame(&mut fixture, &mut grim, capture);
    let captures = next_captures(&mut fixture);
    assert_eq!(tones(&captures), [CaptureTone::ToneMapped]);
    assert!(captures[0].since.is_some(), "the same tone: what changed");
    deliver(&mut fixture, &mut drawer, captures, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_told(third).unwrap().damage,
        [(0, 0, 10, 10)]
    );
    assert_eq!(counts(&mut fixture), (0, 2));
}

/// 4.11: once the HDR window is gone, the captures stay tone mapped for the hold; the loop
/// wakes at its end, and the next frame is clipped again, drawn whole, though the scene did
/// not change.
#[test]
fn the_captures_are_clipped_again_a_hold_after_the_hdr_window_went() {
    let (mut fixture, mut drawer) = hdr_output();
    let (mut hdr_app, toplevel) = window(&mut fixture, Some(&pq()));
    let (mut grim, capture, first) = capturing(&mut fixture);
    let captures = next_captures(&mut fixture);
    assert_eq!(tones(&captures), [CaptureTone::ToneMapped]);
    deliver(&mut fixture, &mut drawer, captures, &mut [&mut grim]);
    grim.destroy_capture_frame(first);
    assert_eq!(
        fixture.state().capture_deadline(),
        None,
        "no wake while the HDR window shows"
    );

    hdr_app.unmap(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut hdr_app]);
    let second = next_frame(&mut fixture, &mut grim, capture);
    let captures = next_captures(&mut fixture);
    assert_eq!(tones(&captures), [CaptureTone::ToneMapped], "held");
    deliver(&mut fixture, &mut drawer, captures, &mut [&mut grim]);
    grim.destroy_capture_frame(second);

    let third = next_frame(&mut fixture, &mut grim, capture);
    wait_for_the_hold(&mut fixture);
    let captures = next_captures(&mut fixture);
    assert_eq!(tones(&captures), [CaptureTone::Clip], "the hold ended");
    assert_eq!(captures[0].since, None, "drawn whole");
    // Nothing changed in the scene: the tone's change draws it.
    assert_eq!(drawer.draw(captures), 1);
    drawer.complete();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(grim.capture_frame_told(third).unwrap().damage, FULL);
    assert_eq!(fixture.state().capture_deadline(), None, "woken once");
}

/// 4.11: on the clip path, a frame of an HDR output that shows content beyond SDR white
/// outside HDR windows (a managed window without headroom, whose clamp on the HDR output is
/// the display's) is counted `hdr_clipped`, and the session warns once.
#[test]
fn a_clip_of_content_beyond_white_outside_hdr_windows_is_counted_and_warned_of_once() {
    let (mut fixture, mut drawer) = hdr_output();
    let (_wide_app, _) = window(&mut fixture, Some(&wide_sdr()));
    let (mut grim, capture, first) = capturing(&mut fixture);
    let captures = next_captures(&mut fixture);
    assert_eq!(tones(&captures), [CaptureTone::Clip], "no HDR window");
    let ((), log) = logged(|| deliver(&mut fixture, &mut drawer, captures, &mut [&mut grim]));
    assert_eq!(log.at_or_above(Level::WARN).len(), 1, "{log:?}");
    assert_eq!(counts(&mut fixture), (1, 0));
    grim.destroy_capture_frame(first);

    let _second = next_frame(&mut fixture, &mut grim, capture);
    let captures = next_captures(&mut fixture);
    let ((), log) = logged(|| deliver(&mut fixture, &mut drawer, captures, &mut [&mut grim]));
    assert!(log.at_or_above(Level::WARN).is_empty(), "once: {log:?}");
    assert_eq!(counts(&mut fixture), (2, 0));
}

/// A source that shows SDR only (an SDR output's scene) is encoded with SDR's plan whatever
/// its windows show: nothing is counted.
#[test]
fn an_sdr_outputs_captures_count_nothing() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (_hdr_app, _) = window(&mut fixture, Some(&pq()));
    let (mut grim, _capture, _first) = capturing(&mut fixture);
    let captures = next_captures(&mut fixture);
    deliver(&mut fixture, &mut drawer, captures, &mut [&mut grim]);
    assert_eq!(counts(&mut fixture), (0, 0));
}

/// 4.11: a window's captures (drawn from its layer) are tone mapped while the window itself
/// is an HDR window, whatever output shows it.
#[test]
fn a_windows_captures_follow_what_the_window_shows() {
    let (mut fixture, _drawer) = hdr_output();
    let (mut app, toplevel, mut lister) = window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let _frame = lister.capture_frame(capture, 64, 48).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let jobs = fixture.state_mut().offscreen_captures(&mut |_, _, _| false);
    assert_eq!(jobs.len(), 1);
    assert_eq!(
        tones(&jobs[0].captures),
        [CaptureTone::Clip],
        "an SDR window"
    );
    drop(jobs);

    describe(&mut fixture, &mut app, toplevel, &pq());
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let jobs = fixture.state_mut().offscreen_captures(&mut |_, _, _| false);
    assert_eq!(jobs.len(), 1, "it rides again");
    assert_eq!(tones(&jobs[0].captures), [CaptureTone::ToneMapped]);
}

/// J-3043 (4.11): a wide-gamut SDR window's captures (from its layer, its decoded values)
/// are gamut mapped as an SDR output shows the window, not clipped channel by channel; an
/// untagged window's are M3's clip, and an HDR window's tone mapped.
#[test]
fn a_wide_gamut_windows_captures_are_gamut_mapped() {
    let (mut fixture, _drawer) = hdr_output();
    let (mut app, toplevel, mut lister) = window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let _frame = lister.capture_frame(capture, 64, 48).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let jobs = fixture.state_mut().offscreen_captures(&mut |_, _, _| false);
    assert_eq!(tones(&jobs[0].captures), [CaptureTone::Clip], "untagged");
    drop(jobs);

    describe(&mut fixture, &mut app, toplevel, &wide_sdr());
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let jobs = fixture.state_mut().offscreen_captures(&mut |_, _, _| false);
    assert_eq!(jobs.len(), 1, "it rides again");
    assert_eq!(tones(&jobs[0].captures), [CaptureTone::GamutMapped]);
}

/// J-2951's R-1 (4.11): an HDR window that showed past the hold in a quiet scene (no frame,
/// no capture) showed until the frame in which it went: that frame's capture is still tone
/// mapped, held from then.
#[test]
fn an_hdr_window_that_goes_after_a_quiet_while_holds_the_tone_from_then() {
    let (mut fixture, mut drawer) = hdr_output();
    let (mut hdr_app, toplevel) = window(&mut fixture, Some(&pq()));
    let (mut grim, capture, first) = capturing(&mut fixture);
    let captures = next_captures(&mut fixture);
    assert_eq!(tones(&captures), [CaptureTone::ToneMapped]);
    deliver(&mut fixture, &mut drawer, captures, &mut [&mut grim]);
    grim.destroy_capture_frame(first);

    std::thread::sleep(HOLD * 2);
    hdr_app.unmap(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut hdr_app]);
    let _second = next_frame(&mut fixture, &mut grim, capture);
    let captures = next_captures(&mut fixture);
    assert_eq!(
        tones(&captures),
        [CaptureTone::ToneMapped],
        "held from the frame the window went in"
    );
    assert!(
        fixture.state().capture_deadline().is_some(),
        "the loop wakes at the hold's end"
    );
}

/// J-2951's R-1 (4.11): a frame that carries no capture still follows a held tone: the hold
/// of an HDR window that went starts with the first frame without it, the loop wakes at its
/// end, and the next capture after that is clipped.
#[test]
fn a_held_tone_follows_the_frames_that_carry_no_capture() {
    let (mut fixture, mut drawer) = hdr_output();
    let (mut hdr_app, toplevel) = window(&mut fixture, Some(&pq()));
    let (mut grim, capture, first) = capturing(&mut fixture);
    let captures = next_captures(&mut fixture);
    assert_eq!(tones(&captures), [CaptureTone::ToneMapped]);
    deliver(&mut fixture, &mut drawer, captures, &mut [&mut grim]);
    grim.destroy_capture_frame(first);

    hdr_app.unmap(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut hdr_app]);
    assert!(
        next_captures(&mut fixture).is_empty(),
        "no capture is due in the frame the window went in"
    );
    assert!(
        fixture.state().capture_deadline().is_some(),
        "the hold runs from that frame"
    );
    wait_for_the_hold(&mut fixture);
    let _second = next_frame(&mut fixture, &mut grim, capture);
    let captures = next_captures(&mut fixture);
    assert_eq!(tones(&captures), [CaptureTone::Clip], "the hold ended");
}

/// J-2935 (4.11): an HDR layer-shell surface (a video wallpaper's) tone maps its output's
/// captures as an HDR window does.
#[test]
fn an_hdr_layer_surface_tone_maps_the_outputs_captures() {
    use crate::testkit::client::LayerSpec;
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

    let (mut fixture, _drawer) = hdr_output();
    let mut client = fixture.connect().unwrap();
    let manager = client.bind_color_manager(2).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    let layer = client
        .create_layer_surface(&LayerSpec::top_panel(Layer::Background, 30))
        .unwrap();
    fixture.roundtrip(&mut client).unwrap();
    client.ack_layer_and_attach(layer).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    let surface = client.get_color_surface(manager, layer).unwrap();
    let creator = client.create_params(manager).unwrap();
    for request in pq() {
        client.params(creator, request).unwrap();
    }
    let description = client.create_from_params(creator).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    client
        .set_surface_description(surface, description, PERCEPTUAL)
        .unwrap();
    client.commit_surface(layer).unwrap();
    fixture.roundtrip(&mut client).unwrap();

    let (_grim, _capture, _first) = capturing(&mut fixture);
    let captures = next_captures(&mut fixture);
    assert_eq!(tones(&captures), [CaptureTone::ToneMapped]);
}

/// ADR-029 decision 25 (CP-M5b-4's K2-1): an HDR window that an opaque SDR window in front
/// covers whole no longer shows: the output's captures are clipped again a hold after it was
/// covered.
#[test]
fn an_hdr_window_covered_by_an_opaque_one_clips_the_captures_after_the_hold() {
    let (mut fixture, mut drawer) = hdr_output();
    let (mut hdr_app, _) = window(&mut fixture, Some(&pq()));
    let hdr = newest_window(&fixture);
    move_in_front(&mut fixture, hdr, (100.0, 100.0));
    let (mut grim, capture, first) = capturing(&mut fixture);
    let captures = next_captures(&mut fixture);
    assert_eq!(tones(&captures), [CaptureTone::ToneMapped], "it shows");
    deliver(&mut fixture, &mut drawer, captures, &mut [&mut grim]);
    grim.destroy_capture_frame(first);

    let (mut sdr_app, _) = cover(&mut fixture, true, (50.0, 50.0));
    settle(&mut fixture, &mut [&mut hdr_app, &mut sdr_app]);
    let second = next_frame(&mut fixture, &mut grim, capture);
    let captures = next_captures(&mut fixture);
    assert_eq!(tones(&captures), [CaptureTone::ToneMapped], "held");
    deliver(&mut fixture, &mut drawer, captures, &mut [&mut grim]);
    grim.destroy_capture_frame(second);

    let _third = next_frame(&mut fixture, &mut grim, capture);
    assert!(
        fixture.state().capture_deadline().is_some(),
        "covered: the hold runs"
    );
    wait_for_the_hold(&mut fixture);
    let captures = next_captures(&mut fixture);
    assert_eq!(tones(&captures), [CaptureTone::Clip], "covered whole");
}

/// The tones of the fixture's output's captures while an HDR window shows behind the SDR
/// window `in_front` sets up (after a frame at least as long as the hold), and whether the
/// loop is to wake for a hold's end.
fn tones_behind(
    in_front: impl FnOnce(&mut Fixture) -> (TestClient, WindowId),
    hdr_at: (f64, f64),
) -> (Vec<CaptureTone>, bool) {
    let (mut fixture, mut drawer) = hdr_output();
    let (mut hdr_app, _) = window(&mut fixture, Some(&pq()));
    let hdr = newest_window(&fixture);
    move_in_front(&mut fixture, hdr, hdr_at);
    let (mut sdr_app, _) = in_front(&mut fixture);
    settle(&mut fixture, &mut [&mut hdr_app, &mut sdr_app]);
    let (mut grim, capture, first) = capturing(&mut fixture);
    let captures = next_captures(&mut fixture);
    deliver(&mut fixture, &mut drawer, captures, &mut [&mut grim]);
    grim.destroy_capture_frame(first);
    std::thread::sleep(HOLD + Duration::from_millis(5));
    let _second = next_frame(&mut fixture, &mut grim, capture);
    let captures = next_captures(&mut fixture);
    (
        tones(&captures),
        fixture.state().capture_deadline().is_some(),
    )
}

/// K2-1: a window in front hides only what its opaque region says: one without an opaque
/// region (its pixels may be translucent) hides nothing.
#[test]
fn an_hdr_window_behind_a_window_without_an_opaque_region_shows() {
    let (tones, wakes) = tones_behind(|f| cover(f, false, (50.0, 50.0)), (100.0, 100.0));
    assert_eq!(tones, [CaptureTone::ToneMapped]);
    assert!(!wakes, "it shows: no hold");
}

/// K2-1: a window in front that fx draws other than as it is (here at half its opacity)
/// hides nothing, whatever its opaque region says.
#[test]
fn an_hdr_window_behind_a_translucent_window_shows() {
    let (tones, wakes) = tones_behind(
        |f| {
            let (client, id) = cover(f, true, (50.0, 50.0));
            f.state_mut().fx.set_opacity(id, 0.5);
            (client, id)
        },
        (100.0, 100.0),
    );
    assert_eq!(tones, [CaptureTone::ToneMapped]);
    assert!(!wakes, "it shows: no hold");
}

/// wp_alpha_modifier_v1 (J-3075's "when"): a window in front drawn at an alpha under 1
/// hides nothing, whatever its opaque region says (as Smithay's surface elements and the
/// scene's `PlacedSurface` read it).
#[test]
fn an_hdr_window_behind_an_alpha_modified_window_shows() {
    let (tones, wakes) = tones_behind(
        |f| {
            let mut client = f.connect().unwrap();
            let contents = ShmContents::White {
                width: 256,
                height: 192,
            };
            f.map_toplevel_with(&mut client, contents, |client, toplevel| {
                client.set_opaque_region(toplevel, [0, 0, 256, 192], &[])?;
                client.set_alpha_multiplier(toplevel, u32::MAX / 2)
            })
            .unwrap();
            settle(f, &mut [&mut client]);
            let id = newest_window(f);
            move_in_front(f, id, (50.0, 50.0));
            (client, id)
        },
        (100.0, 100.0),
    );
    assert_eq!(tones, [CaptureTone::ToneMapped]);
    assert!(!wakes, "it shows: no hold");
}

/// K2-1: an HDR window that an opaque window covers in part still shows.
#[test]
fn an_hdr_window_covered_in_part_shows() {
    let (tones, wakes) = tones_behind(|f| cover(f, true, (50.0, 50.0)), (280.0, 100.0));
    assert_eq!(tones, [CaptureTone::ToneMapped]);
    assert!(!wakes, "it shows: no hold");
}

/// K2-1: the guard of [`tones_behind`]: an HDR window that the opaque window covers whole
/// does not show, and the captures are clipped once the hold since the first frame ended.
#[test]
fn an_hdr_window_behind_an_opaque_window_from_the_start_does_not_show() {
    let (tones, _) = tones_behind(|f| cover(f, true, (50.0, 50.0)), (100.0, 100.0));
    assert_eq!(tones, [CaptureTone::Clip]);
}

/// K2-1: while the cube shows on the output (or an overview mode, today's or a declared one),
/// it draws the windows its own way: an HDR window that an opaque one covers on the desktop
/// counts.
#[test]
fn every_window_counts_while_the_cube_shows() {
    use crate::app::color::HdrContent;
    use crate::elements::scene::{SceneCover, SceneCube};
    let (mut fixture, _drawer) = hdr_output();
    let (_hdr_app, _) = window(&mut fixture, Some(&pq()));
    let hdr = newest_window(&fixture);
    move_in_front(&mut fixture, hdr, (100.0, 100.0));
    let (_sdr_app, _) = cover(&mut fixture, true, (50.0, 50.0));
    let id = fixture.output_id();
    let mut scene = fixture.state_mut().scene_for(id);
    let area = koke_geom::Rect::new(
        koke_geom::Point::new(0, 0),
        koke_geom::Size::new(MODE.0, MODE.1).unwrap(),
    )
    .unwrap();
    assert!(!HdrContent::shown_in(&scene, area).hdr, "covered");
    scene.cube = Some(SceneCube {
        background: SceneCover {
            id: smithay::backend::renderer::element::Id::new(),
            color: smithay::backend::renderer::Color32F::new(0.0, 0.0, 0.0, 1.0),
        },
        faces: Vec::new(),
    });
    assert!(HdrContent::shown_in(&scene, area).hdr, "the cube shows it");
    // J-6935 (O4's stage 3): so does a declared mode's scene (the default package's expo,
    // cube and switcher draw the windows their own way on the product path).
    scene.cube = None;
    assert!(!HdrContent::shown_in(&scene, area).hdr, "covered again");
    scene.declared = Some(crate::elements::declared::SceneDeclared {
        background: Some(SceneCover {
            id: smithay::backend::renderer::element::Id::new(),
            color: smithay::backend::renderer::Color32F::new(0.1, 0.1, 0.1, 1.0),
        }),
        nodes: Vec::new(),
    });
    assert!(
        HdrContent::shown_in(&scene, area).hdr,
        "a declared mode shows it"
    );
}

/// S10's s10-capture (m5b-plan 7.2; J-3182): a session's end line counts the frames it
/// delivered, clipped and tone mapped (`frames`, `hdr_clipped`, `hdr_tonemapped_frames`, as
/// `kokectl debug capture` names them). As kokewm's log format writes them, a session of an
/// HDR output's capture with an HDR window shown logs the lines of the shared fixture
/// `tests/fixtures/s10-log.txt` (the time, the pid and the executable only by their shape),
/// which the e2e's `tty_report::names` reads as S10's report reads kokewm.log.
#[test]
fn a_sessions_end_counts_its_frames_as_the_pinned_lines() {
    use crate::testkit::log_capture::written;

    const PINNED: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/s10-log.txt"
    ));
    // The fixture is made inside: spans of another subscriber are not this one's.
    let ((), text) = written(|| {
        let (mut fixture, mut drawer) = hdr_output();
        let (mut hdr_app, _) = window(&mut fixture, Some(&pq()));
        let (mut grim, capture, first) = capturing(&mut fixture);
        let captures = next_captures(&mut fixture);
        deliver(
            &mut fixture,
            &mut drawer,
            captures,
            &mut [&mut grim, &mut hdr_app],
        );
        assert_eq!(counts(&mut fixture), (0, 1));
        grim.destroy_capture_frame(first);
        grim.destroy_capture(capture);
        settle(&mut fixture, &mut [&mut grim]);
    });

    // A line's time (up to the first space), its pid and its executable by their shape.
    let shape = |line: &str| {
        let (time, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest: Vec<String> = rest
            .split(' ')
            .map(|word| match word.split_once('=') {
                Some(("pid", _)) => "pid=PID".to_owned(),
                Some(("exe", _)) => "exe=EXE".to_owned(),
                _ => word.to_owned(),
            })
            .collect();
        (
            time.replace(|c: char| c.is_ascii_digit(), "0"),
            rest.join(" "),
        )
    };
    let here = |line: &&str| line.contains(" capture session ");
    assert_eq!(
        text.lines().filter(here).map(shape).collect::<Vec<_>>(),
        PINNED.lines().filter(here).map(shape).collect::<Vec<_>>(),
        "written:\n{text}"
    );
}
