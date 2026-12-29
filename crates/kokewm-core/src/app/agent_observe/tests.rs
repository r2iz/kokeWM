// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: observations through the State on fake drawers, in the runtime's order
//! (`app::runtime::shots`): what an image covers, which points of it still hold, and that
//! nothing of a view outlives it or reaches another.

use koke_geom::{Framebuffer, Size};
use koke_render::OffscreenUse;
use smithay::utils::{Physical, Rectangle};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use super::handover::FD_HANDS_MOST;
use super::*;
use crate::app::clock::pinned::Pin;
use crate::app::overview::{End, Mode};
use crate::app::policy::bridge::Effect;
use crate::app::screenshot::{Due, ShotLook};
use crate::config::ModContext;
use crate::elements::layer::layer_geometry;
use crate::output::capture::{CaptureEncode, HostImage};
use crate::testkit::client::{
    ClientToplevel, LayerSpec, PopupParent, PopupSpec, ShmContents, TestClient,
};
use crate::testkit::fake_capture::FakeCaptureDrawer;
use crate::testkit::fixture::{Fixture, OutputSpec};
use crate::wm::ops::WmOp;

const ROOMY: OffscreenUse = OffscreenUse {
    in_use: 0,
    budget: 1 << 30,
};

struct Rig {
    fixture: Fixture,
    drawer: FakeCaptureDrawer,
}

impl Rig {
    fn new(outputs: &[(i32, i32, u32)]) -> Self {
        let specs: Vec<_> = (outputs.iter())
            .map(|&(w, h, scale)| OutputSpec {
                mode: (w, h),
                scale,
            })
            .collect();
        Self {
            fixture: Fixture::with_outputs(&specs).unwrap(),
            drawer: FakeCaptureDrawer::new(),
        }
    }

    fn state(&mut self) -> &mut State {
        self.fixture.state_mut()
    }

    /// A client whose 64 × 48 window's corner of the frame is at `at`.
    fn window(&mut self, at: (f64, f64)) -> (TestClient, ClientToplevel, WindowId) {
        let mut client = self.fixture.connect().unwrap();
        let toplevel = self.fixture.map_toplevel(&mut client).unwrap();
        let id = self.state().windows.world().stack[0];
        self.place(id, at);
        (client, toplevel, id)
    }

    fn place(&mut self, id: WindowId, (x, y): (f64, f64)) {
        let size = self.state().windows.rect(id).unwrap().size();
        let rect = Rect::new(Point::new(x, y), size).unwrap();
        self.state().apply_effect(Effect::Wm(WmOp::Place(id, rect)));
    }

    fn view(&mut self, grant: u64, scope: Scope) -> Viewer {
        let viewer = Viewer { grant, scope };
        self.state().agent_view_begin(viewer);
        viewer
    }

    /// The runtime's draw step of the window shots: how many it drew.
    fn draw_windows(&mut self) -> usize {
        let now = self.state().clock.now();
        self.state().window_shots_step_begins();
        let mut drawn = 0;
        for job in self.state().window_shot_jobs() {
            assert!(job.raw);
            let state = self.fixture.state_mut();
            if state.window_shot_due(&job, ShotLook::Raw, now) != Due::Draw {
                continue;
            }
            let scale = job.scale.as_f64();
            let bbox = job.window.bbox_with_popups();
            let geometry = layer_geometry(job.window.geometry(), job.scale);
            let edge = |v: i32| (f64::from(v) * scale).round() as i32;
            let surfaces = Rectangle::<i32, Physical>::new(
                (edge(bbox.loc.x), edge(bbox.loc.y)).into(),
                (edge(bbox.size.w), edge(bbox.size.h)).into(),
            );
            let rect = surfaces.merge(geometry);
            let admitted = state
                .window_shot_admit(&job, rect.size, ROOMY, 0, None)
                .unwrap();
            state.window_shot_drawn(job.n, rect, geometry);
            let encode = state.window_shot_encode(admitted).unwrap();
            self.paint(vec![encode], (rect.size.w, rect.size.h));
            drawn += 1;
        }
        drawn
    }

    /// One frame of each output: how many captures they carried.
    fn draw_outputs(&mut self) -> usize {
        let mut drawn = 0;
        for id in self.fixture.output_ids() {
            let captures = self.state().scene_for(id).captures;
            let mode = self.state().output_frame(id).unwrap().mode_size();
            drawn += captures.len();
            self.paint(captures, (mode.w(), mode.h()));
        }
        drawn
    }

    fn paint(&mut self, captures: Vec<CaptureEncode>, (w, h): (i32, i32)) {
        self.drawer.paint(HostImage {
            size: Size::<i32, Framebuffer>::new(w, h).unwrap(),
            stride: w as usize * 4,
            bytes: vec![255; (w * h * 4) as usize],
        });
        self.drawer.draw(captures);
        self.drawer.complete();
    }

    /// Follows the shots until none is under way: a writer answers before its shot goes.
    fn finish_shots(&mut self) {
        let finished = (0..10_000).any(|_| {
            self.state().refresh_published();
            std::thread::sleep(Duration::from_millis(1));
            self.state().captures_running() == 0
        });
        assert!(finished);
    }

    /// The answer to the observation asked for, once its writer is done.
    fn answer(&mut self, viewer: Viewer) -> Result<Observation, ObserveError> {
        for _ in 0..10_000 {
            self.state().refresh_published();
            if self.state().agent_observations_settled() == [viewer.grant] {
                return match self.state().agent_observe(viewer)? {
                    Observed::Ready(observation) => Ok(observation),
                    Observed::Pending => panic!("settled"),
                };
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("no answer");
    }

    fn observe(&mut self, viewer: Viewer) -> Result<Observation, ObserveError> {
        assert_eq!(self.state().agent_observe(viewer)?, Observed::Pending);
        match viewer.scope {
            Scope::Window(_) => assert_eq!(self.draw_windows(), 1),
            Scope::Desktop => {
                let outputs = self.fixture.output_ids().len();
                assert_eq!(self.draw_outputs(), outputs);
            }
        }
        self.answer(viewer)
    }

    /// The whole image of `id`, piece by piece.
    fn pieces(&mut self, viewer: Viewer, id: &str) -> Vec<u8> {
        let mut png = Vec::new();
        let mut at = Some(0);
        while let Some(offset) = at {
            let chunk = self.state().agent_image_read(viewer, id, offset).unwrap();
            assert!(chunk.data.len() <= CHUNK);
            png.extend(chunk.data);
            at = chunk.next;
        }
        png
    }

    /// Why no fd of the image of `id` is given.
    fn no_fd(&mut self, viewer: Viewer, id: &str) -> ObserveError {
        let handed = self.state().agent_image_fd(viewer, id);
        handed.expect_err("no fd")
    }

    fn point(
        &mut self,
        viewer: Viewer,
        seen: &Observation,
        at: (f64, f64),
    ) -> Result<(f64, f64), ObserveError> {
        (self
            .state()
            .agent_observed_point(viewer, &seen.id, at, false))
        .map(|p| (p.x(), p.y()))
    }

    fn popup(&mut self, client: &mut TestClient, of: ClientToplevel, at: (i32, i32)) {
        let popup = client
            .create_popup(PopupParent::Toplevel(of), PopupSpec::at(at, (64, 48)))
            .unwrap();
        client.commit_popup(popup).unwrap();
        self.fixture.roundtrip(client).unwrap();
        client
            .ack_popup_and_attach(popup, ShmContents::Zero)
            .unwrap();
        self.fixture.roundtrip(client).unwrap();
    }
}

const ONE: &[(i32, i32, u32)] = &[(1280, 800, 120)];
const FRACTIONAL: &[(i32, i32, u32)] = &[(1920, 1200, 180)];
/// 1280x800 logical at 1.5, and 1280x400 at 1 right of it.
const TWO: &[(i32, i32, u32)] = &[(1920, 1200, 180), (1280, 400, 120)];

#[test]
fn a_windows_image_is_uncut_and_its_pixels_map_onto_the_window() {
    let mut rig = Rig::new(FRACTIONAL);
    let (_client, _, id) = rig.window((100.0, 100.0));
    let viewer = rig.view(7, Scope::Window(id));
    let seen = rig.observe(viewer).unwrap();
    assert_eq!(seen.mapping.image_size, (96, 72));
    assert_eq!(seen.mapping.logical_size, (64.0, 48.0));
    assert_eq!(rig.point(viewer, &seen, (60.0, 30.0)), Ok((40.0, 20.0)));
    assert_eq!(
        rig.point(viewer, &seen, (96.0, 0.0)),
        Err(ObserveError::OutsideTarget)
    );
    let [window] = &seen.windows[..] else {
        panic!("its own window alone");
    };
    assert_eq!((window.rect.left(), window.rect.width()), (0.0, 64.0));

    let png = rig.pieces(viewer, &seen.id);
    assert_eq!(png.len(), seen.bytes);
    let decoder = png::Decoder::new(std::io::Cursor::new(png));
    let info = decoder.read_info().unwrap().info().size();
    assert_eq!(info, (96, 72));
    let end = rig
        .state()
        .agent_image_read(viewer, &seen.id, seen.bytes as u64);
    assert_eq!(
        end,
        Ok(ImageChunk {
            data: Vec::new(),
            next: None
        })
    );
    let past = seen.bytes as u64 + 1;
    assert_eq!(
        rig.state().agent_image_read(viewer, &seen.id, past),
        Err(ObserveError::InvalidRequest)
    );
}

#[test]
fn a_popup_past_the_corner_keeps_the_windows_points_where_input_takes_them() {
    let mut rig = Rig::new(FRACTIONAL);
    let (mut client, toplevel, id) = rig.window((300.0, 300.0));
    rig.popup(&mut client, toplevel, (-20, -10));
    let viewer = rig.view(1, Scope::Window(id));
    let seen = rig.observe(viewer).unwrap();
    assert_eq!(seen.mapping.origin_px, (30.0, 15.0));
    assert_eq!(rig.point(viewer, &seen, (3.0, 3.0)), Ok((-18.0, -8.0)));
    assert_eq!(rig.point(viewer, &seen, (120.0, 81.0)), Ok((60.0, 44.0)));
    // Beside the popup and above the window: transparent, nothing to hit.
    assert_eq!(
        rig.point(viewer, &seen, (125.0, 3.0)),
        Err(ObserveError::OutsideTarget)
    );
}

#[test]
fn only_what_lies_at_the_point_makes_it_stale() {
    let mut rig = Rig::new(ONE);
    let (mut client, toplevel, id) = rig.window((100.0, 100.0));
    let viewer = rig.view(1, Scope::Window(id));
    let seen = rig.observe(viewer).unwrap();

    client.attach_shm(toplevel, ShmContents::Pattern).unwrap();
    rig.fixture.roundtrip(&mut client).unwrap();
    rig.place(id, (500.0, 200.0));
    assert_eq!(rig.point(viewer, &seen, (10.0, 10.0)), Ok((10.0, 10.0)));
    assert_eq!(
        (rig.state()).agent_observed_point(viewer, &seen.id, (10.0, 10.0), true),
        Err(ObserveError::StaleObservation),
        "its content changed"
    );

    rig.popup(&mut client, toplevel, (30, 0));
    assert_eq!(rig.point(viewer, &seen, (10.0, 10.0)), Ok((10.0, 10.0)));
    assert_eq!(
        rig.point(viewer, &seen, (40.0, 10.0)),
        Err(ObserveError::StaleObservation),
        "a popup opened there"
    );

    client
        .set_window_geometry(toplevel, [0, 0, 50, 40])
        .unwrap();
    client.commit(toplevel).unwrap();
    rig.fixture.roundtrip(&mut client).unwrap();
    assert_eq!(
        rig.point(viewer, &seen, (10.0, 10.0)),
        Err(ObserveError::StaleObservation),
        "it was resized"
    );
}

#[test]
fn a_change_between_the_draw_and_the_answer_is_not_taken_for_what_was_drawn() {
    let mut rig = Rig::new(ONE);
    let (mut client, toplevel, id) = rig.window((100.0, 100.0));
    let viewer = rig.view(1, Scope::Window(id));
    rig.state().agent_observe(viewer).unwrap();
    rig.draw_windows();
    rig.popup(&mut client, toplevel, (0, 0));
    let seen = rig.answer(viewer).unwrap();
    assert_eq!(
        rig.point(viewer, &seen, (10.0, 10.0)),
        Err(ObserveError::StaleObservation)
    );
    let now = rig.state().agent_view_change(viewer).unwrap();
    assert!(now.revision > seen.revision);
}

#[test]
fn an_ended_view_leaves_nothing_and_is_not_drawn() {
    let mut rig = Rig::new(ONE);
    let (_client, _, id) = rig.window((100.0, 100.0));
    let viewer = rig.view(1, Scope::Window(id));
    let other = rig.view(2, Scope::Window(id));
    let seen = rig.observe(viewer).unwrap();
    assert_eq!(
        rig.state().agent_image_read(other, &seen.id, 0),
        Err(ObserveError::StaleObservation),
        "another grant to see the same window"
    );
    assert_eq!(
        rig.point(other, &seen, (1.0, 1.0)),
        Err(ObserveError::StaleObservation)
    );
    let elsewhere = Viewer {
        scope: Scope::Desktop,
        ..viewer
    };
    assert_eq!(
        rig.state().agent_image_read(elsewhere, &seen.id, 0),
        Err(ObserveError::InactiveGrant)
    );

    rig.finish_shots();
    rig.state().agent_observe(viewer).unwrap();
    assert_eq!(rig.state().captures_running(), 1);
    rig.state().agent_view_end(1);
    assert_eq!(rig.draw_windows(), 0, "revoked before it was drawn");
    rig.state().refresh_published();
    assert_eq!(rig.state().captures_running(), 0);
    assert_eq!(
        rig.state().agent_image_read(viewer, &seen.id, 0),
        Err(ObserveError::InactiveGrant)
    );

    // The same number and window again (never so in use) knows nothing of the earlier one.
    let viewer = rig.view(1, Scope::Window(id));
    rig.state().agent_observe(viewer).unwrap();
    assert_eq!(rig.draw_windows(), 1);
    rig.state().agent_view_end(1);
    rig.view(1, Scope::Window(id));
    rig.finish_shots();
    assert!(rig.state().agent_observations_settled().is_empty());
    assert!(rig.observe(other).is_ok(), "the other goes on");
}

#[test]
fn a_hidden_or_protected_window_is_not_observed() {
    let mut rig = Rig::new(ONE);
    let (mut client, toplevel, id) = rig.window((100.0, 100.0));
    let viewer = rig.view(1, Scope::Window(id));
    let minimize = |rig: &mut Rig, on| {
        let op = WmOp::SetMinimized(id, on);
        rig.state().apply_effect(Effect::Wm(op));
    };
    minimize(&mut rig, true);
    assert_eq!(rig.observe(viewer), Err(ObserveError::TargetHidden));
    minimize(&mut rig, false);
    rig.state().agent_observe(viewer).unwrap();
    rig.draw_windows();
    client
        .set_title(toplevel, "Authentication required")
        .unwrap();
    client.commit(toplevel).unwrap();
    rig.fixture.roundtrip(&mut client).unwrap();
    assert_eq!(rig.answer(viewer), Err(ObserveError::ProtectedContent));
    assert_eq!(rig.observe(viewer), Err(ObserveError::ProtectedContent));
}

#[test]
fn a_window_mapped_again_is_another_target() {
    let mut rig = Rig::new(ONE);
    let (mut client, toplevel, id) = rig.window((100.0, 100.0));
    let viewer = rig.view(1, Scope::Window(id));
    let seen = rig.observe(viewer).unwrap();
    client.destroy_toplevel(toplevel).unwrap();
    rig.fixture.roundtrip(&mut client).unwrap();
    assert_eq!(
        rig.point(viewer, &seen, (1.0, 1.0)),
        Err(ObserveError::TargetUnavailable)
    );
    let again = rig.window((100.0, 100.0)).2;
    assert_ne!(again, id);
    assert_eq!(rig.observe(viewer), Err(ObserveError::TargetUnavailable));
}

#[test]
fn the_desktops_image_is_every_output_and_maps_onto_the_desktop() {
    let mut rig = Rig::new(TWO);
    // A debug build may take seconds to encode this image, which is not what is tested.
    let start = rig.state().clock.now();
    let _pin = Pin::at(start);
    let (_client, _, id) = rig.window((1300.0, 100.0));
    let viewer = rig.view(1, Scope::Desktop);
    let seen = rig.observe(viewer).unwrap();
    assert_eq!(seen.mapping.image_size, (3840, 1200));
    assert_eq!(seen.windows.len(), 1);
    let corner = seen.windows[0].rect.origin();
    let px = |x: f64, y: f64| (x * 1.5, y * 1.5);
    let inside = (corner.x() + 10.0, corner.y() + 10.0);
    assert_eq!(rig.point(viewer, &seen, px(inside.0, inside.1)), Ok(inside));
    assert_eq!(
        rig.point(viewer, &seen, px(600.0, 600.0)),
        Err(ObserveError::OutsideTarget),
        "no window there"
    );
    assert_eq!(
        rig.point(viewer, &seen, px(1300.0, 700.0)),
        Err(ObserveError::OutsideTarget),
        "no output there"
    );
    rig.place(id, (1330.0, 100.0));
    assert_eq!(
        rig.point(viewer, &seen, px(inside.0, inside.1)),
        Err(ObserveError::StaleObservation)
    );
}

#[test]
fn a_window_turned_since_makes_the_desktops_points_stale() {
    let mut rig = Rig::new(ONE);
    let (_client, _, id) = rig.window((100.0, 300.0));
    let viewer = rig.view(1, Scope::Desktop);
    let seen = rig.observe(viewer).unwrap();
    let corner = seen.windows[0].rect.origin();
    let at = (corner.x() + 40.0, corner.y() + 20.0);
    assert_eq!(rig.point(viewer, &seen, at), Ok(at));
    rig.state().fx_mut().set_rotation(id, 0.1);
    assert_eq!(
        rig.point(viewer, &seen, at),
        Err(ObserveError::StaleObservation)
    );
}

#[test]
fn a_window_or_panel_put_over_a_point_of_the_desktop_makes_it_stale() {
    let mut rig = Rig::new(ONE);
    let _low = rig.window((100.0, 300.0));
    let viewer = rig.view(1, Scope::Desktop);
    let seen = rig.observe(viewer).unwrap();
    let corner = seen.windows[0].rect.origin();
    let at = (corner.x() + 40.0, corner.y() + 20.0);
    let clear = (corner.x() + 2.0, corner.y() + 2.0);
    assert_eq!(rig.point(viewer, &seen, at), Ok(at));

    let (_over, _, over) = rig.window((900.0, 300.0));
    assert_eq!(rig.point(viewer, &seen, at), Ok(at), "elsewhere");
    rig.place(over, (120.0, 300.0));
    assert_eq!(
        rig.point(viewer, &seen, at),
        Err(ObserveError::StaleObservation)
    );
    assert_eq!(rig.point(viewer, &seen, clear), Ok(clear));

    let mut panel = rig.fixture.connect().unwrap();
    let spec = LayerSpec {
        exclusive_zone: 0,
        ..LayerSpec::top_panel(Layer::Overlay, 700)
    };
    let layer = panel.create_layer_surface(&spec).unwrap();
    panel.commit_layer(layer).unwrap();
    rig.fixture.roundtrip(&mut panel).unwrap();
    panel.ack_layer_and_attach(layer).unwrap();
    rig.fixture.roundtrip(&mut panel).unwrap();
    assert_eq!(
        rig.point(viewer, &seen, clear),
        Err(ObserveError::StaleObservation),
        "under a panel"
    );
}

#[test]
fn the_desktop_is_refused_whole_while_a_protected_window_is_open() {
    let mut rig = Rig::new(ONE);
    let _plain = rig.window((100.0, 100.0));
    let viewer = rig.view(1, Scope::Desktop);
    rig.state().agent_observe(viewer).unwrap();

    let (mut client, toplevel, id) = rig.window((400.0, 100.0));
    client.set_app_id(toplevel, "org.gnome.Pinentry").unwrap();
    client.commit(toplevel).unwrap();
    rig.fixture.roundtrip(&mut client).unwrap();
    rig.draw_outputs();
    assert_eq!(rig.answer(viewer), Err(ObserveError::ProtectedContent));
    let op = WmOp::SetMinimized(id, true);
    rig.state().apply_effect(Effect::Wm(op));
    assert_eq!(
        rig.observe(viewer),
        Err(ObserveError::ProtectedContent),
        "a preview may show a hidden one"
    );
}

/// The draw itself tells what it showed, also when no look of the loop met it.
#[test]
fn a_protected_window_gone_by_the_answer_still_refuses_it() {
    let mut rig = Rig::new(TWO);
    // A debug build may take seconds to encode this image, which is not what is tested.
    let start = rig.state().clock.now();
    let _pin = Pin::at(start);
    let viewer = rig.view(1, Scope::Desktop);
    rig.state().agent_observe(viewer).unwrap();
    // Kept from the loop's looks, which would refuse it before the draw.
    let flight = (rig
        .state()
        .agent_observe
        .view(viewer)
        .unwrap()
        .flight
        .take())
    .unwrap();
    let (mut client, toplevel, _) = rig.window((400.0, 100.0));
    client.set_title(toplevel, "pinentry").unwrap();
    client.commit(toplevel).unwrap();
    rig.fixture.roundtrip(&mut client).unwrap();
    assert_eq!(rig.draw_outputs(), 2);
    client.destroy_toplevel(toplevel).unwrap();
    rig.fixture.roundtrip(&mut client).unwrap();
    assert_eq!(rig.state().observable(Scope::Desktop), Ok(()));
    rig.state().agent_observe.view(viewer).unwrap().flight = Some(flight);
    assert_eq!(rig.answer(viewer), Err(ObserveError::ProtectedContent));
}

#[test]
fn a_lock_ends_every_view() {
    let mut rig = Rig::new(ONE);
    let (_client, _, id) = rig.window((100.0, 100.0));
    let viewer = rig.view(1, Scope::Window(id));
    let seen = rig.observe(viewer).unwrap();
    rig.state().agent_observe(viewer).unwrap();
    rig.draw_windows();
    let mut locker = rig.fixture.connect().unwrap();
    locker.lock_session().unwrap();
    rig.fixture.dispatch_requests(&locker).unwrap();
    assert!(rig.state().session_locked());
    assert_eq!(
        rig.state().agent_image_read(viewer, &seen.id, 0),
        Err(ObserveError::Locked)
    );
    assert_eq!(rig.no_fd(viewer, &seen.id), ObserveError::Locked);
    assert_eq!(rig.state().agent_observe(viewer), Err(ObserveError::Locked));
    rig.state().follow_agent_observations();
    assert!(rig.state().agent_observe.views.is_empty());
}

#[test]
fn images_and_observations_do_not_pile_up() {
    let mut rig = Rig::new(ONE);
    let (_client, _, id) = rig.window((100.0, 100.0));
    let start = rig.state().clock.now();
    let pin = Pin::at(start);
    let viewer = rig.view(1, Scope::Window(id));
    let seen: Vec<_> = (0..=NOTES).map(|_| rig.observe(viewer).unwrap()).collect();
    let (first, second, last) = (&seen[0], &seen[1], &seen[NOTES]);
    assert_eq!(
        rig.point(viewer, first, (1.0, 1.0)),
        Err(ObserveError::StaleObservation)
    );
    assert_eq!(rig.point(viewer, second, (1.0, 1.0)), Ok((1.0, 1.0)));
    assert!(
        rig.state().agent_image_read(viewer, &second.id, 0).is_err(),
        "the latest image alone"
    );
    assert!(rig.state().agent_image_read(viewer, &last.id, 0).is_ok());
    pin.set(start.checked_add(IMAGE_LIFE).unwrap());
    assert!(rig.state().agent_image_read(viewer, &last.id, 0).is_err());
    rig.state().follow_agent_observations();
    assert!(rig.state().agent_observe.views[&1].image.is_none());
    assert_eq!(rig.point(viewer, last, (1.0, 1.0)), Ok((1.0, 1.0)));
}

/// The whole file, whose end `pread` tells.
fn contents(fd: &OwnedFd, bytes: usize) -> Vec<u8> {
    let mut all = vec![0; bytes + 1];
    let read = pread(fd, &mut all, 0).unwrap();
    all.truncate(read);
    all
}

#[test]
fn a_file_of_an_image_has_the_bytes_the_pieces_have_and_outlives_the_view() {
    let mut rig = Rig::new(ONE);
    let (_client, _, id) = rig.window((100.0, 100.0));
    let viewer = rig.view(1, Scope::Window(id));
    let other = rig.view(2, Scope::Window(id));
    let seen = rig.observe(viewer).unwrap();
    assert_eq!(rig.no_fd(viewer, "o-0"), ObserveError::StaleObservation);
    assert_eq!(rig.no_fd(other, &seen.id), ObserveError::StaleObservation);
    let (fd, bytes) = rig.state().agent_image_fd(viewer, &seen.id).unwrap();
    assert_eq!(bytes, seen.bytes);
    let png = contents(&fd, bytes);
    assert_eq!(png.len(), bytes);
    // Whoever has a copy moves the offset of them all.
    rustix::fs::seek(&fd, rustix::fs::SeekFrom::End(0)).unwrap();
    assert_eq!(rig.pieces(viewer, &seen.id), png);

    let newer = rig.observe(viewer).unwrap();
    assert_eq!(rig.no_fd(viewer, &seen.id), ObserveError::StaleObservation);
    assert!(rig.state().agent_image_fd(viewer, &newer.id).is_ok());
    rig.state().agent_view_end(1);
    assert_eq!(rig.no_fd(viewer, &newer.id), ObserveError::InactiveGrant);
    assert_eq!(contents(&fd, bytes), png);
}

#[test]
fn past_the_files_a_grant_gets_in_a_while_its_image_is_still_read_in_pieces() {
    let mut rig = Rig::new(ONE);
    let (_client, _, id) = rig.window((100.0, 100.0));
    let start = rig.state().clock.now();
    let pin = Pin::at(start);
    let viewer = rig.view(1, Scope::Window(id));
    let other = rig.view(2, Scope::Window(id));
    let seen = rig.observe(viewer).unwrap();
    for _ in 0..FD_HANDS_MOST {
        assert!(rig.state().agent_image_fd(viewer, &seen.id).is_ok());
    }
    assert_eq!(rig.no_fd(viewer, &seen.id), ObserveError::Limit);
    assert_eq!(rig.pieces(viewer, &seen.id).len(), seen.bytes);
    // Neither another image of this grant nor this image's limit on another grant.
    let again = rig.observe(viewer).unwrap();
    assert_eq!(rig.no_fd(viewer, &again.id), ObserveError::Limit);
    let theirs = rig.observe(other).unwrap();
    assert!(rig.state().agent_image_fd(other, &theirs.id).is_ok());

    pin.set(start.checked_add(IMAGE_LIFE).unwrap());
    assert_eq!(rig.no_fd(viewer, &again.id), ObserveError::StaleObservation);
    let later = rig.observe(viewer).unwrap();
    assert!(rig.state().agent_image_fd(viewer, &later.id).is_ok());
}

#[test]
fn an_observation_nothing_draws_fails_in_time() {
    let mut rig = Rig::new(ONE);
    let start = rig.state().clock.now();
    let pin = Pin::at(start);
    let viewer = rig.view(1, Scope::Desktop);
    rig.state().agent_observe(viewer).unwrap();
    pin.set(start.checked_add(OBSERVE_WITHIN).unwrap());
    assert_eq!(rig.answer(viewer), Err(ObserveError::CaptureFailed));
    rig.state().refresh_published();
    assert_eq!(rig.state().captures_running(), 0);
}

/// An overview draws windows away from where input finds them: the desktop is taken once it
/// is gone, and taken again if it opened before the draw.
#[test]
fn the_desktop_is_taken_only_at_rest() {
    let mut rig = Rig::new(ONE);
    rig.fixture.bypass_trial_markers();
    let start = rig.state().clock.now();
    let pin = Pin::at(start);
    let _window = rig.window((100.0, 100.0));
    let output = rig.fixture.output_id();
    let viewer = rig.view(1, Scope::Desktop);
    rig.state().agent_observe(viewer).unwrap();
    rig.state().open_overview(Mode::Expo, output, None);
    assert!(rig.state().modes_draw_windows());
    assert_eq!(rig.draw_outputs(), 1, "asked before it opened");
    let dropped = (0..10_000).any(|_| {
        std::thread::sleep(Duration::from_millis(1));
        rig.state().refresh_published();
        let flight = rig.state().agent_observe.views[&1].flight.as_ref();
        flight.is_some_and(|flight| flight.shot.is_none())
    });
    assert!(dropped, "once its writer is done");
    rig.state().refresh_published();
    assert_eq!(rig.draw_outputs(), 0, "it waits");
    assert!(rig.state().agent_observations_settled().is_empty());
    rig.state().end_overview(End::Superseded);
    assert!(!rig.state().modes_draw_windows());
    // The window's own opening ends first.
    let taken = (1..=20).any(|step| {
        pin.set(
            start
                .checked_add(step * Duration::from_millis(100))
                .unwrap(),
        );
        rig.state().refresh_published();
        rig.draw_outputs() == 1
    });
    assert!(taken);
    assert!(rig.answer(viewer).is_ok());
}

/// ADR-045 decision 4: a window hidden from every capture is not observed; one hidden from the
/// shares alone is.
#[test]
fn a_window_hidden_from_every_capture_is_not_observed() {
    for (from, refused) in [("shares", false), ("captures", true)] {
        let dir = tempfile::tempdir().unwrap();
        let rules = format!("[[capture.hide]]\ntitle = \"Vault\"\nfrom = \"{from}\"\n");
        std::fs::write(dir.path().join("config.toml"), rules).unwrap();
        let mut rig = Rig::new(ONE);
        let (mut client, toplevel, id) = rig.window((100.0, 100.0));
        let viewer = rig.view(1, Scope::Window(id));
        rig.state()
            .start_config(Some(dir.path().to_owned()), ModContext::Tty);
        client.set_title(toplevel, "Vault").unwrap();
        client.commit(toplevel).unwrap();
        rig.fixture.roundtrip(&mut client).unwrap();
        let observed = rig.observe(viewer);
        if refused {
            assert_eq!(observed, Err(ObserveError::ProtectedContent));
        } else {
            assert!(observed.is_ok(), "{observed:?}");
        }
    }
}
