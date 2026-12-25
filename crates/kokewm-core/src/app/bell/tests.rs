// SPDX-License-Identifier: GPL-3.0-or-later
//! The bell against the headless fixture: whose ring flashes what, for how long the outputs
//! draw for it, and when it does nothing.

use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_time::MonoTime;
use smithay::backend::input::AxisRelativeDirection;

use super::{RING_SPACING, Spacing, WIDTH, Windows};
use crate::app::clock::pinned::Pin;
use crate::app::policy::bridge::Effect;
use crate::app::presentation::Redraw;
use crate::app::trial::{TrialPlace, Trials};
use crate::config::{BellConfig, Config};
use crate::elements::scene::{ScanoutShape, SceneScanoutShape};
use crate::input::binding::Action;
use crate::input::{AxisFrame, AxisSource, InputEvent, OutputId};
use crate::output::FrameId;
use crate::testkit::client::{
    ClientSurface, ClientToplevel, PopupParent, PopupSpec, ShmContents, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::KEY_LEFTMETA;
use crate::wm::WindowId;
use crate::wm::ops::{WindowMode, WmOp};

fn ms(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a valid size")).expect("a valid rect")
}

/// Two outputs and a client with a window at (100, 100) of 64x48 on the left one, at 1000 ms.
struct Desk {
    pin: Pin,
    fixture: Fixture,
    client: TestClient,
    top: ClientToplevel,
    window: WindowId,
}

const AT: (f64, f64, f64, f64) = (100.0, 100.0, 64.0, 48.0);

impl Desk {
    fn new() -> Self {
        let pin = Pin::at(ms(1000));
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let top = fixture.map_toplevel(&mut client).expect("mapped");
        let (window, _) = fixture.state().windows().iter().next().expect("a window");
        let mut desk = Self {
            pin,
            fixture,
            client,
            top,
            window,
        };
        desk.apply(WmOp::Place(window, rect(AT.0, AT.1, AT.2, AT.3)));
        desk.fixture.state_mut().take_redraw();
        desk
    }

    fn configured(bell: BellConfig) -> Self {
        let mut desk = Self::new();
        desk.fixture.state_mut().use_config(Config {
            bell,
            ..Config::default()
        });
        desk.fixture.state_mut().take_redraw();
        desk
    }

    fn apply(&mut self, op: WmOp) {
        self.fixture.state_mut().apply_effect(Effect::Wm(op));
        self.fixture.roundtrip(&mut self.client).expect("settled");
    }

    fn outputs(&self) -> [OutputId; 2] {
        let ids = self.fixture.output_ids();
        [ids[0], ids[1]]
    }

    fn ring_for(&mut self, surface: Option<ClientSurface>) {
        self.client.ring_bell(surface).expect("a request");
        self.fixture.roundtrip(&mut self.client).expect("settled");
    }

    fn ring(&mut self) {
        self.ring_for(Some(self.top.into()));
    }

    /// Magnifies the output the pointer is on, by Super and the wheel.
    fn zoom(&mut self) {
        self.fixture
            .state_mut()
            .start_effects(Trials::open(TrialPlace {
                state: None,
                bypass: true,
                build: None,
            }));
        self.fixture.key(KEY_LEFTMETA, true);
        self.fixture.inject(InputEvent::PointerAxis(AxisFrame {
            source: AxisSource::Wheel,
            relative_direction: [AxisRelativeDirection::Identical; 2],
            value: [0.0, -15.0],
            v120: [0, -120],
            stop: [false, false],
            time_us: 5_000,
        }));
        self.fixture.key(KEY_LEFTMETA, false);
    }

    /// The edges flashed on output `id` in its scene for `t`, and how opaque each is.
    fn flashed(&mut self, id: OutputId, t: MonoTime) -> Vec<(Rect<f64, GlobalLogical>, f32)> {
        let scene = self.fixture.state_mut().scene_at(id, t);
        assert!(scene.overlays.is_empty(), "nothing a capture shows");
        scene
            .scanout_shapes
            .into_iter()
            .map(|shape| match shape.shape {
                ScanoutShape::Border {
                    rect, width, color, ..
                } => {
                    assert_eq!(width, WIDTH);
                    (rect, color.a())
                }
                other => panic!("a flash: {other:?}"),
            })
            .collect()
    }

    fn redraw_pending(&self) -> bool {
        self.fixture.state().redraw_pending()
    }
}

#[test]
fn what_comes_too_soon_after_the_last_let_through_is_held() {
    let mut spacing = Spacing::default();
    assert_eq!(RING_SPACING, Duration::from_millis(500));
    let admitted = [0, 250, 499, 500, 750, 1000].map(|t| spacing.admits(ms(t)));
    assert_eq!(admitted, [true, false, false, true, false, true]);
}

/// The frame of the window that rang flashes on the output that shows it, whichever of its
/// surfaces the ring names.
#[test]
fn a_ring_flashes_the_frame_of_its_window() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs();
    let frame = rect(AT.0, AT.1, AT.2, AT.3);
    desk.ring();
    assert_eq!(desk.flashed(left, ms(1010)), [(frame, 1.0)]);
    assert_eq!(desk.flashed(right, ms(1010)), []);

    let child = desk
        .client
        .create_subsurface(desk.top, (0, 0))
        .expect("a child");
    let popup = desk
        .client
        .create_popup(
            PopupParent::Toplevel(desk.top),
            PopupSpec::at((0, 0), (10, 10)),
        )
        .expect("a popup");
    desk.client.commit_popup(popup).expect("committed");
    desk.fixture.roundtrip(&mut desk.client).expect("settled");
    for (n, surface) in [ClientSurface::from(child), popup.into()]
        .into_iter()
        .enumerate()
    {
        let t = ms(2000 + 1000 * n as u64);
        desk.pin.set(t);
        desk.ring_for(Some(surface));
        assert_eq!(desk.flashed(left, t), [(frame, 1.0)], "{surface:?}");
    }
}

/// A ring for no window flashes the edge of the output the pointer is on.
#[test]
fn a_ring_for_no_window_flashes_an_outputs_edge() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs();
    let area = |desk: &Desk, id| {
        let frame = desk.fixture.state().output_frame(id).expect("an output");
        frame.logical_rect().to_f64()
    };
    let edge = area(&desk, right);
    desk.fixture
        .pointer_at(edge.left() + 50.0, edge.top() + 50.0);
    desk.ring_for(None);
    assert_eq!(desk.flashed(left, ms(1010)), []);
    assert_eq!(desk.flashed(right, ms(1010)), [(edge, 1.0)]);

    desk.pin.set(ms(2000));
    let unmapped = desk.client.create_toplevel().expect("a toplevel");
    desk.ring_for(Some(unmapped.into()));
    assert_eq!(desk.flashed(right, ms(2010)), [(edge, 1.0)], "not mapped");
}

/// Outputs draw while a flash goes on, and once more for its end; then nothing is asked.
#[test]
fn an_idle_desk_draws_for_a_flash_and_stops() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs();
    assert!(!desk.redraw_pending());
    desk.ring();
    let asked = desk.fixture.state_mut().take_redraw();
    assert!(asked.damage_of(left).is_some(), "the first frame");
    assert!(asked.damage_of(right).is_none(), "it shows none of it");
    let mut frame = |id, at: u64| {
        desk.pin.set(ms(at));
        let flashes = desk.flashed(id, ms(at)).len();
        let state = desk.fixture.state_mut();
        state.animation_frame_drawn(id, Redraw::Submitted(FrameId(at)));
        (flashes, state.take_redraw().animating.contains(&id))
    };
    assert_eq!(frame(right, 1005), (0, false), "it shows none of it");
    assert_eq!(frame(left, 1005), (1, true));
    assert_eq!(frame(left, 1200), (1, true));
    assert_eq!(frame(left, 1399), (1, true), "its end is to draw");
    assert_eq!(frame(left, 1410), (0, false));
    assert!(!desk.redraw_pending());
}

/// Rings of a client count half a second apart; another client's are its own.
#[test]
fn a_client_that_rings_on_is_held() {
    let mut desk = Desk::new();
    let [left, _] = desk.outputs();
    desk.ring();
    let second = desk.fixture.map_toplevel(&mut desk.client).expect("mapped");
    desk.pin.set(ms(1450));
    desk.ring_for(Some(second.into()));
    assert_eq!(desk.flashed(left, ms(1450)), [], "too soon");

    let mut other = desk.fixture.connect().expect("a client");
    let top = desk.fixture.map_toplevel(&mut other).expect("mapped");
    other.ring_bell(Some(top.into())).expect("a request");
    desk.fixture.roundtrip(&mut other).expect("settled");
    assert_eq!(desk.flashed(left, ms(1450)).len(), 1, "another's first");

    desk.pin.set(ms(1500));
    desk.ring();
    assert_eq!(desk.flashed(left, ms(1500)).len(), 2);
}

/// A window the user does not see flashes nothing, nor does one behind a fullscreen window
/// or a mode that draws the windows elsewhere.
#[test]
fn a_ring_shows_nothing_where_its_window_is_not_seen() {
    let mut desk = Desk::new();
    let [left, _] = desk.outputs();
    let window = desk.window;
    desk.apply(WmOp::SetMinimized(window, true));
    desk.fixture.state_mut().take_redraw();
    desk.ring();
    assert!(!desk.redraw_pending(), "nothing to draw");
    desk.apply(WmOp::SetMinimized(window, false));

    desk.pin.set(ms(2000));
    let front = desk.fixture.map_toplevel(&mut desk.client).expect("mapped");
    let front_id = desk.fixture.state().windows().world().stack[0];
    assert_ne!(front_id, window);
    desk.apply(WmOp::Place(front_id, rect(AT.0, AT.1, AT.2, AT.3)));
    desk.ring();
    assert_eq!(desk.flashed(left, ms(2010)).len(), 1, "behind a window");
    desk.apply(WmOp::SetMode(front_id, WindowMode::Fullscreen));
    assert_eq!(desk.flashed(left, ms(2010)), [], "behind a fullscreen one");

    desk.pin.set(ms(3000));
    desk.ring_for(Some(front.into()));
    assert_eq!(
        desk.flashed(left, ms(3010)).len(),
        1,
        "the fullscreen one's own"
    );
    let area = rect(0.0, 0.0, 1000.0, 1000.0);
    let state = desk.fixture.state_mut();
    assert_eq!(
        state.scene_flashes(left, &area, ms(3010), Windows::Away),
        []
    );
    assert!(!state.bell_needs_frame(left, ms(3010)));
}

/// On a zoomed output the edge flashes: the window is not where it rests there.
#[test]
fn a_ring_on_a_zoomed_output_flashes_its_edge() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs();
    desk.ring();
    let state = desk.fixture.state_mut();
    let area = state
        .output_frame(left)
        .expect("an output")
        .logical_rect()
        .to_f64();
    let other = state
        .output_frame(right)
        .expect("an output")
        .logical_rect()
        .to_f64();
    let edges = |shapes: Vec<SceneScanoutShape>| -> Vec<_> {
        shapes
            .into_iter()
            .map(|shape| match shape.shape {
                ScanoutShape::Border { rect, .. } => rect,
                other => panic!("a flash: {other:?}"),
            })
            .collect()
    };
    let warped = state.scene_flashes(left, &area, ms(1010), Windows::Warped);
    assert_eq!(edges(warped), [area]);
    let warped = state.scene_flashes(right, &other, ms(1010), Windows::Warped);
    assert_eq!(edges(warped), [], "it shows none of the window");
}

/// Many clients' windows on a zoomed output share its edge: it flashes once for their rings,
/// not at each.
#[test]
fn rings_of_many_windows_flash_a_zoomed_outputs_edge_once() {
    let mut desk = Desk::new();
    let [left, _] = desk.outputs();
    desk.fixture.pointer_at(400.0, 300.0);
    desk.zoom();
    let warped = |desk: &mut Desk, t| {
        let scene = desk.fixture.state_mut().scene_at(left, t);
        scene.post.is_some_and(|post| post.warp.is_some())
    };
    let edge = {
        let frame = desk.fixture.state().output_frame(left).expect("an output");
        frame.logical_rect().to_f64()
    };
    let mut others = [(); 2].map(|()| {
        let mut client = desk.fixture.connect().expect("a client");
        let top = desk.fixture.map_toplevel(&mut client).expect("mapped");
        (client, top)
    });

    desk.pin.set(ms(2000));
    assert!(warped(&mut desk, ms(2000)), "zoomed");
    desk.ring();
    assert_eq!(desk.flashed(left, ms(2000)), [(edge, 1.0)]);
    for ((client, top), t) in others.iter_mut().zip([2160, 2320]) {
        desk.pin.set(ms(t));
        client.ring_bell(Some((*top).into())).expect("a request");
        desk.fixture.roundtrip(client).expect("settled");
        assert_eq!(desk.flashed(left, ms(t)).len(), 1, "the first one's");
    }
    assert_eq!(desk.flashed(left, ms(2410)), [], "it ended");
    assert!(!desk.fixture.state().bell_needs_frame(left, ms(2410)));
}

/// Behind the lock, a ring neither shows nor starts anything, then or at the unlock.
#[test]
fn a_ring_does_nothing_on_a_locked_screen() {
    let mut desk = Desk::configured(BellConfig {
        visual: true,
        command: Some(vec!["play".into()]),
    });
    let [left, _] = desk.outputs();
    desk.ring();
    assert_eq!(desk.fixture.state_mut().take_actions().len(), 1);
    let mut locker = desk.fixture.connect().expect("a client");
    locker.lock_session().expect("a lock");
    desk.fixture.roundtrip(&mut locker).expect("settled");
    assert!(desk.fixture.state().session_locked());
    assert_eq!(
        desk.flashed(left, ms(1010)),
        [],
        "a flash the lock came over"
    );

    desk.pin.set(ms(2000));
    desk.fixture.state_mut().take_redraw();
    desk.ring();
    assert!(!desk.redraw_pending());
    assert_eq!(desk.fixture.state_mut().take_actions(), []);
    assert!(desk.fixture.state().bell.flashes.is_idle(ms(2000)));

    for id in desk.outputs() {
        desk.fixture.state_mut().lock_frame_shown(id);
    }
    desk.fixture.roundtrip(&mut locker).expect("settled");
    locker.unlock_session().expect("an unlock");
    desk.fixture.roundtrip(&mut locker).expect("settled");
    assert!(!desk.fixture.state().session_locked());
    assert_eq!(desk.flashed(left, ms(2010)), [], "nothing at the unlock");
}

/// `[bell] visual = false` and `command`: the command starts without a flash, half a second
/// apart whoever rings.
#[test]
fn the_configuration_chooses_what_a_ring_does() {
    let argv = vec!["play".to_owned(), "bell.oga".to_owned()];
    let mut desk = Desk::configured(BellConfig {
        visual: false,
        command: Some(argv.clone()),
    });
    let mut other = desk.fixture.connect().expect("a client");
    desk.ring();
    assert!(!desk.redraw_pending(), "no frame");
    other.ring_bell(None).expect("a request");
    desk.fixture.roundtrip(&mut other).expect("settled");
    let started = desk.fixture.state_mut().take_actions();
    assert_eq!(
        started,
        [Action::BellCommand(argv.clone())],
        "once for both"
    );
    desk.pin.set(ms(1500));
    desk.ring();
    let started = desk.fixture.state_mut().take_actions();
    assert_eq!(started, [Action::BellCommand(argv)]);

    let mut silent = Desk::new();
    silent.ring();
    assert_eq!(silent.fixture.state_mut().take_actions(), [], "the default");
}

/// A flash goes with its window, at once or as the window's client goes.
#[test]
fn a_flash_goes_with_its_window() {
    let mut desk = Desk::new();
    let [left, _] = desk.outputs();
    desk.ring();
    desk.client.destroy_toplevel(desk.top).expect("destroyed");
    desk.fixture.roundtrip(&mut desk.client).expect("settled");
    assert_eq!(desk.flashed(left, ms(1010)), []);
    assert!(!desk.fixture.state().bell_needs_frame(left, ms(1010)));

    desk.pin.set(ms(2000));
    let top = desk
        .fixture
        .map_toplevel_with(&mut desk.client, ShmContents::Zero, |_, _| Ok(()))
        .expect("mapped");
    desk.client.ring_bell(Some(top.into())).expect("a request");
    desk.fixture.roundtrip(&mut desk.client).expect("settled");
    assert_eq!(desk.flashed(left, ms(2010)).len(), 1);
    let Desk {
        mut fixture,
        client,
        pin: _pin,
        ..
    } = desk;
    fixture.disconnect(client).expect("gone");
    let state = fixture.state_mut();
    assert!(state.scene_at(left, ms(2020)).scanout_shapes.is_empty());
    assert!(!state.bell_needs_frame(left, ms(2020)));
}
