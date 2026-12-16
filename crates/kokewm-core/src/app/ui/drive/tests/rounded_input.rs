// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (W8 group B; judgment-log J-11438, W7C-R3-3, -4, -6, -7; chapter 151 W8-R2#1, #4,
//! #5): the input of a rounded window's corners as the output's frames clip its client.
//! Input takes the clips of the frame an output submitted, not of one it only prepared; a
//! button held across a frame that cuts the corner under it lets the pointer go at its
//! release, also when the release and the next press waited for the policy; a pointer
//! confined while its corner was square never leaves through it once it rounds, nor steps
//! into a hole of the client's input region there; a press where a frame cut the corner
//! while its radius springs to square is the decoration's, as its hit; and a confined
//! pointer stays in the box the frame drew the client in, and out of the corners another
//! output's frames cut.

use std::rc::Rc;
use std::time::Duration;

use koke_geom::{GlobalLogical, OutputFrame, Point};
use koke_policy::contract::ui::{
    UiAnimation, UiCase, UiDecoration, UiMask, UiRole, UiSpring, UiStyle,
};
use koke_policy::contract::{Command, WindowState};
use koke_time::{Clock, MonoTime};
use smithay::utils::{Physical, Rectangle};

use super::{Hosted, hosted_window};
use crate::app::State;
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::focus::{FocusTarget, Hit};
use crate::app::policy::bridge;
use crate::app::presentation::{FrameId, Redraw};
use crate::app::ui::paint::decorations::LatestPieces;
use crate::app::ui::test_support::bar;
use crate::decor::{Edge, Part};
use crate::elements::effect::Radii;
use crate::elements::layer::{ClientClip, client_geometry};
use crate::elements::scene::tree_origin_at;
use crate::input::OutputId;
use crate::testkit::client::{
    ClientSurface, ClientToplevel, ConstraintEvent, ConstraintLifetime, SeatEvent, ShmContents,
    TestClient,
};
use crate::testkit::fixture::{Fixture, OutputSpec};
use crate::testkit::input_codes::BTN_LEFT;
use crate::wm::WindowId;

/// The client's lower corners rounded 16 (the frame's radius), as a frame draws them.
const ROUNDED: Radii = Radii([0.0, 0.0, 16.0, 16.0]);

/// A window under a 30 px bar whose frame resizes and rounds its corners by `radius`.
fn rounded(radius: f32) -> UiDecoration {
    let mut decoration = bar(30);
    decoration.root.role = Some(UiRole::ResizeEdge);
    decoration.root.style.as_mut().unwrap().corner_radius = Some(radius);
    decoration
}

/// Where the frames of the fixture's output draw window `id`'s client.
struct Drawn {
    output: OutputId,
    out: OutputFrame,
    tree: smithay::utils::Point<i32, Physical>,
    rect: Rectangle<i32, Physical>,
    geometry: Rectangle<i32, smithay::utils::Logical>,
}

impl Drawn {
    fn of(state: &State, output: OutputId, id: WindowId) -> Self {
        let out = state.output_frame(output).unwrap();
        let window = state.windows().get(id).unwrap().window().clone();
        let loc = state.geometry_corner(&window, state.windows.shown_at(id).unwrap());
        let tree = tree_origin_at(&window, loc, &out).unwrap();
        let rect = client_geometry(&window, tree, out.scale()).unwrap();
        Self {
            output,
            out,
            tree,
            rect,
            geometry: window.geometry(),
        }
    }

    /// The middle of the client's lower-left pixel on the desktop.
    fn corner(&self) -> Point<f64, GlobalLogical> {
        let rect = self.rect;
        let corner = self
            .out
            .physical_to_global(Point::new(rect.loc.x, rect.loc.y + rect.size.h - 1));
        Point::new(corner.x() + 0.5, corner.y() + 0.5)
    }

    /// The output prepares a frame that draws window `id`'s client through `clip`, as the
    /// runtime does (`Runtime::scene_at`): its pieces kept, its layers attached. It does not
    /// submit it.
    fn prepare(&self, state: &mut State, id: WindowId, clip: ClientClip) {
        let kept = LatestPieces::new(
            Rc::new(Vec::new()),
            self.tree,
            self.out.scale(),
            self.rect,
            self.geometry,
        )
        .with_client_clip(Some(clip));
        state.ui_paint.keep_latest(self.output, vec![(id, kept)]);
        let now = state.clock.now();
        let scene = state.scene_at(self.output, now);
        state.scene_layers_attached(self.output, &scene);
    }

    /// [`Self::prepare`] of the client's box through `radii`, then the output submits it as
    /// its frame `frame`.
    fn submit(&self, state: &mut State, id: WindowId, radii: Radii, frame: u64) {
        let clip = ClientClip {
            rect: self.rect,
            radii,
        };
        self.prepare(state, id, clip);
        state.output_redrawn(self.output, Redraw::Submitted(FrameId(frame)));
    }
}

fn on_client(client: &TestClient, top: ClientToplevel) -> bool {
    matches!(client.pointer_focus(), Some(ClientSurface::Toplevel(t)) if t == top)
}

fn left(client: &TestClient) -> bool {
    client
        .seat_events()
        .iter()
        .any(|e| matches!(e, SeatEvent::PointerLeave { .. }))
}

fn pressed(client: &TestClient) -> bool {
    client
        .seat_events()
        .iter()
        .any(|e| matches!(e, SeatEvent::Button { .. }))
}

/// J-11438 (f), W7C-R3-6: a frame that cuts the corner under a still pointer takes the pointer
/// from the client once its output submits it, not while it is prepared (a present that fails
/// leaves the old frame on the screen), nor when the output redraws nothing.
#[test]
fn a_frame_that_cuts_the_corner_under_the_pointer_takes_it_once_it_is_submitted() {
    let (mut hosted, mut client, top, id) = hosted_window(rounded(16.0));
    let fixture = &mut hosted.fixture;
    let output = fixture.output_id();
    let drawn = Drawn::of(fixture.state(), output, id);
    drawn.submit(fixture.state_mut(), id, Radii::SQUARE, 1);
    let corner = drawn.corner();
    fixture.pointer_at(corner.x(), corner.y());
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(on_client(&client, top), "on the client's square corner");

    let clip = ClientClip {
        rect: drawn.rect,
        radii: ROUNDED,
    };
    drawn.prepare(fixture.state_mut(), id, clip);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let hit = fixture.state().hit(corner);
    assert!(
        on_client(&client, top)
            && matches!(hit, Some(Hit::Surface { target: FocusTarget::Window(w), .. }) if w == id),
        "a prepared frame changes no hit: focus {:?}, hit {hit:?}",
        client.pointer_focus()
    );
    fixture
        .state_mut()
        .output_redrawn(output, Redraw::Unchanged);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(on_client(&client, top), "nor a redraw of nothing new");

    fixture
        .state_mut()
        .output_redrawn(output, Redraw::Submitted(FrameId(2)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let hit = fixture.state().hit(corner);
    assert!(
        client.pointer_focus().is_none()
            && matches!(hit, Some(Hit::Decoration(w, Part::Edge(Edge::BottomLeft))) if w == id),
        "the submitted frame cut it: focus {:?}, hit {hit:?}",
        client.pointer_focus()
    );
}

/// W7C-R3-4: a frame that cuts the corner under a pointer whose button holds the client (its
/// grab keeps the pointer there) leaves the pointer to be given again: the release gives it
/// to what is under it now, so the next press is the decoration's alone.
#[test]
fn a_corner_cut_while_a_button_holds_the_client_takes_the_pointer_at_the_release() {
    let (mut hosted, mut client, top, id) = hosted_window(rounded(16.0));
    let fixture = &mut hosted.fixture;
    let output = fixture.output_id();
    let drawn = Drawn::of(fixture.state(), output, id);
    drawn.submit(fixture.state_mut(), id, Radii::SQUARE, 1);
    let corner = drawn.corner();
    fixture.pointer_at(corner.x(), corner.y());
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(on_client(&client, top), "the client has the press");

    drawn.submit(fixture.state_mut(), id, ROUNDED, 2);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(on_client(&client, top), "the held button keeps it there");
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let released = client.pointer_focus();
    client.take_seat_events();
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let again = pressed(&client);
    fixture.button(BTN_LEFT, false);
    assert!(
        released.is_none() && !again,
        "the client keeps the pointer past the release ({released:?}) or hears the next press \
         ({again})"
    );
}

/// Of `events`, which began with the pointer on `from`, the pointer's enters to `top`, the
/// buttons heard there and its leaves of it, in the order heard.
fn heard_on(
    events: &[SeatEvent],
    from: Option<ClientToplevel>,
    top: ClientToplevel,
) -> Vec<SeatEvent> {
    let mut on = from;
    let mut heard = Vec::new();
    for event in events {
        match event {
            SeatEvent::PointerEnter { surface, .. } => {
                on = *surface;
                if on == Some(top) {
                    heard.push(event.clone());
                }
            }
            SeatEvent::PointerLeave { surface } => {
                if *surface == Some(top) {
                    heard.push(event.clone());
                }
                on = None;
            }
            SeatEvent::Button { .. } if on == Some(top) => heard.push(event.clone()),
            _ => {}
        }
    }
    heard
}

/// W8-R2#5: [`a_corner_cut_while_a_button_holds_the_client_takes_the_pointer_at_the_release`]
/// with the release and the next press held for the policy's answer: once it is in, the
/// release lets the pointer go before the press is dispatched, so the client hears one
/// release and a leave, and not the press.
#[test]
fn a_corner_cut_while_a_button_holds_the_client_takes_the_pointer_at_a_held_release() {
    let (mut hosted, mut client, top, id) = hosted_window(rounded(16.0));
    let fixture = &mut hosted.fixture;
    let output = fixture.output_id();
    let drawn = Drawn::of(fixture.state(), output, id);
    drawn.submit(fixture.state_mut(), id, Radii::SQUARE, 1);
    let corner = drawn.corner();
    fixture.pointer_at(corner.x(), corner.y());
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(on_client(&client, top), "the client has the press");
    drawn.submit(fixture.state_mut(), id, ROUNDED, 2);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(on_client(&client, top), "the held button keeps it there");
    client.take_seat_events();

    let awaited = fixture.state_mut().policy.pretend_awaiting();
    fixture.button(BTN_LEFT, false);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        fixture.state().input_waits() && client.seat_events().is_empty(),
        "the release and the press wait: {:?}",
        client.seat_events()
    );
    fixture.state_mut().policy.pretend_answered(awaited);
    fixture.state_mut().policy_due();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let heard = heard_on(&client.take_seat_events(), Some(top), top);
    fixture.button(BTN_LEFT, false);
    assert_eq!(
        heard,
        [
            SeatEvent::Button {
                button: BTN_LEFT,
                pressed: false
            },
            SeatEvent::PointerLeave { surface: Some(top) },
        ],
        "one release, then the leave; not the press"
    );
}

/// W8-R2#5: a window mapped over the corner while the button holds the client there gets the
/// pointer at the held release, before the held press, which is its.
#[test]
fn a_window_mapped_over_a_held_corner_gets_the_pointer_before_a_held_press() {
    let (mut hosted, mut client, top, id) = hosted_window(rounded(16.0));
    let output = hosted.fixture.output_id();
    let drawn = Drawn::of(hosted.fixture.state(), output, id);
    drawn.submit(hosted.fixture.state_mut(), id, Radii::SQUARE, 1);
    let corner = drawn.corner();
    hosted.fixture.pointer_at(corner.x(), corner.y());
    hosted.fixture.button(BTN_LEFT, true);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    drawn.submit(hosted.fixture.state_mut(), id, ROUNDED, 2);
    // Its client is (0, 70)..(64, 118): over the corner, its own upper corners square.
    let over = super::ssd_toplevel(&mut client, "over");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    hosted.place_next(0.0, 40.0);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(over, super::white(64, 48))
        .expect("mapped");
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    assert!(on_client(&client, top), "the held button keeps it there");
    client.take_seat_events();

    let fixture = &mut hosted.fixture;
    let awaited = fixture.state_mut().policy.pretend_awaiting();
    fixture.button(BTN_LEFT, false);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        fixture.state().input_waits() && client.seat_events().is_empty(),
        "the release and the press wait: {:?}",
        client.seat_events()
    );
    fixture.state_mut().policy.pretend_answered(awaited);
    fixture.state_mut().policy_due();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let events = client.take_seat_events();
    fixture.button(BTN_LEFT, false);
    let released = SeatEvent::Button {
        button: BTN_LEFT,
        pressed: false,
    };
    assert_eq!(
        heard_on(&events, Some(top), top),
        [released, SeatEvent::PointerLeave { surface: Some(top) }],
        "the client under it hears the release and the leave"
    );
    let over_heard = heard_on(&events, Some(top), over);
    assert!(
        matches!(
            over_heard[..],
            [
                SeatEvent::PointerEnter { .. },
                SeatEvent::Button {
                    button: BTN_LEFT,
                    pressed: true
                }
            ]
        ),
        "the window over it gets the pointer, then the press: {over_heard:?}"
    );
}

/// W7C-R3-7: a pointer confined while the client's corner was drawn square, where the corner's
/// square is (but inside its arc), stays confined when a frame rounds the corner under it: a
/// motion out through the corner leaves it where it is (the arc would give it to the
/// decoration, whose leave ends the confinement).
#[test]
fn a_pointer_confined_while_its_corner_was_square_stays_when_the_corner_rounds_under_it() {
    let (mut hosted, mut client, top, id) = hosted_window(rounded(16.0));
    let fixture = &mut hosted.fixture;
    let output = fixture.output_id();
    let drawn = Drawn::of(fixture.state(), output, id);
    drawn.submit(fixture.state_mut(), id, Radii::SQUARE, 1);
    let origin = super::frame(fixture, id).origin();
    let (x, y) = (origin.x(), origin.y());
    // The lower-left square of a corner of 16 is x 0..16, y 62..78 of the frame; (10, 68) is
    // inside its arc.
    fixture.pointer_at(x + 9.0, y + 67.0);
    let confine = client
        .confine_pointer(top, None, ConstraintLifetime::Persistent)
        .expect("a confinement");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_by(1.0, 1.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.constraint_events(confine),
        [ConstraintEvent::Confined]
    );

    drawn.submit(fixture.state_mut(), id, ROUNDED, 2);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        on_client(&client, top),
        "inside the arc: still the client's"
    );
    client.take_seat_events();
    fixture.pointer_by(-9.0, 9.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let at = fixture.state().pointer_location();
    let (px, py) = (at.x() - x, at.y() - y);
    let left = left(&client);
    assert!(
        (px, py) == (10.0, 68.0) && !left,
        "stays at (10, 68): ({px}, {py}), never left ({left}): {:?}",
        client.constraint_events(confine)
    );
    assert_eq!(
        client.constraint_events(confine),
        [ConstraintEvent::Confined],
        "still confined"
    );
}

/// W8-R2#4: a pointer confined in a client's corner, inside its arc, that rounds under it
/// does not step into a hole of the client's input region there: the hit in the hole is the
/// decoration's, whose leave would end the confinement.
#[test]
fn a_pointer_confined_in_a_rounded_corner_does_not_step_into_an_input_region_hole() {
    let (mut hosted, mut client, top, id) = hosted_window(rounded(16.0));
    let fixture = &mut hosted.fixture;
    let output = fixture.output_id();
    let drawn = Drawn::of(fixture.state(), output, id);
    drawn.submit(fixture.state_mut(), id, Radii::SQUARE, 1);
    // The client is x 0..64, y 30..78 of the frame; the hole is the frame's (13, 68).
    client
        .set_input_region(top, [0, 0, 64, 48], &[[13, 38, 1, 1]])
        .expect("an input region");
    client.commit(top).expect("committed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let origin = super::frame(fixture, id).origin();
    let (x, y) = (origin.x(), origin.y());
    fixture.pointer_at(x + 9.0, y + 67.0);
    let confine = client
        .confine_pointer(top, None, ConstraintLifetime::Persistent)
        .expect("a confinement");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_by(1.0, 1.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.constraint_events(confine),
        [ConstraintEvent::Confined]
    );

    drawn.submit(fixture.state_mut(), id, ROUNDED, 2);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        on_client(&client, top),
        "inside the arc: still the client's"
    );
    client.take_seat_events();
    fixture.pointer_by(3.0, 0.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let at = fixture.state().pointer_location();
    let (px, py) = (at.x() - x, at.y() - y);
    let left = left(&client);
    assert!(
        (px, py) == (10.0, 68.0) && !left,
        "stays at (10, 68): ({px}, {py}), never left ({left}): {:?}",
        client.constraint_events(confine)
    );
    assert_eq!(
        client.constraint_events(confine),
        [ConstraintEvent::Confined],
        "still confined"
    );
}

/// W8-R2#1: a window across two outputs, its client's corners drawn square on the left one
/// and rounded on the right one; a pointer confined on the left one goes across into the
/// client's middle on the right one, and a motion into the right one's cut corner (outside
/// its arc, where the hit there is the decoration's) leaves it on the client, still confined.
#[test]
fn a_confined_pointer_into_another_outputs_cut_corner_stays_confined() {
    let side = OutputSpec {
        mode: (1280, 800),
        scale: 120,
    };
    let mut hosted = Hosted::on(Fixture::with_outputs(&[side, side]).expect("a fixture"));
    hosted.send(vec![super::declare(1, 1, rounded(16.0))]);
    let mut client = hosted.fixture.connect().expect("a client");
    // Its client is (1240, 130)..(1304, 178): x 1240..1280 on the left output.
    let (top, id) = hosted.map_ssd_at(&mut client, "t", (1240.0, 100.0));
    let fixture = &mut hosted.fixture;
    let [square, round] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    Drawn::of(fixture.state(), square, id).submit(fixture.state_mut(), id, Radii::SQUARE, 1);
    Drawn::of(fixture.state(), round, id).submit(fixture.state_mut(), id, ROUNDED, 1);
    fixture.pointer_at(1250.0, 150.0);
    let confine = client
        .confine_pointer(top, None, ConstraintLifetime::Persistent)
        .expect("a confinement");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_by(1.0, 0.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.constraint_events(confine),
        [ConstraintEvent::Confined]
    );
    client.take_seat_events();

    fixture.pointer_by(44.0, -10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let at = fixture.state().pointer_location();
    assert_eq!(
        (at.x(), at.y()),
        (1295.0, 140.0),
        "across, into the client's middle on the right output"
    );
    fixture.pointer_by(-44.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    // The right output's lower-right corner square is (1288, 162)..(1304, 178); (1302, 176)
    // is outside its arc.
    fixture.pointer_by(51.0, 26.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let at = fixture.state().pointer_location();
    let left = left(&client);
    assert!(
        on_client(&client, top) && !left,
        "on the client at {at:?}, never left ({left}): {:?}",
        client.constraint_events(confine)
    );
    assert_eq!(
        client.constraint_events(confine),
        [ConstraintEvent::Confined],
        "still confined"
    );
}

/// J-11438: a confined pointer stays in the box the output's last submitted frame drew the
/// client in, which is where the hit gives the client the pointer: here the client grew 20 px
/// wider since (its next frame not submitted yet), and a motion onto the part the frame did
/// not draw stops at the drawn box instead of reaching the decoration, whose leave would end
/// the confinement. (The confinement area of the surface's own box, J-11438 (b), takes the
/// motion there.)
#[test]
fn a_pointer_confined_to_a_rounded_window_stays_in_the_box_its_frame_drew() {
    let (mut hosted, mut client, top, id) = hosted_window(rounded(16.0));
    let fixture = &mut hosted.fixture;
    let output = fixture.output_id();
    let drawn = Drawn::of(fixture.state(), output, id);
    let mut narrower = drawn.rect;
    narrower.size.w -= 20;
    drawn.prepare(
        fixture.state_mut(),
        id,
        ClientClip {
            rect: narrower,
            radii: ROUNDED,
        },
    );
    fixture
        .state_mut()
        .output_redrawn(output, Redraw::Submitted(FrameId(1)));
    let origin = super::frame(fixture, id).origin();
    let (x, y) = (origin.x(), origin.y());
    fixture.pointer_at(x + 30.0, y + 50.0);
    let confine = client
        .confine_pointer(top, None, ConstraintLifetime::Persistent)
        .expect("a confinement");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_by(1.0, 0.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.constraint_events(confine),
        [ConstraintEvent::Confined]
    );
    client.take_seat_events();

    fixture.pointer_by(20.0, 0.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let at = fixture.state().pointer_location();
    let px = at.x() - x;
    let left = left(&client);
    assert!(
        px < 44.0 && !left,
        "in the drawn box (x < 44): {px}, never left ({left}): {:?}",
        client.constraint_events(confine)
    );
    assert_eq!(
        client.constraint_events(confine),
        [ConstraintEvent::Confined],
        "still confined"
    );
}

/// W7C-R3-3, correctness m2: while a window's corner radius springs back to square (it was
/// restored from maximized, where its corners are 16), a frame draws the client's corner cut
/// although the tree's client area has it square: the seat's hit there is the frame's resize
/// band, and so are the decoration's hover and press, which starts the resize.
#[test]
fn a_press_in_a_corner_cut_while_its_radius_springs_to_square_starts_the_resize() {
    let mut decoration = rounded(0.0);
    decoration.insets_cases.clear();
    decoration.root.children[0].present = None;
    decoration.root.cases.push(UiCase {
        when: UiMask::of([1]),
        style: UiStyle {
            corner_radius: Some(16.0),
            ..UiStyle::default()
        },
    });
    decoration.root.animation = Some(UiAnimation::Spring(UiSpring {
        response: 5.0,
        damping_fraction: 1.0,
    }));
    let (mut hosted, mut client, top, id) = hosted_window(decoration);
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    set_state(&mut hosted, &mut client, top, id, WindowState::Maximized);
    pin.set(after(t0, Duration::from_secs(60)));
    set_state(&mut hosted, &mut client, top, id, WindowState::Normal);
    let now = after(t0, Duration::from_millis(60_100));
    pin.set(now);

    let fixture = &mut hosted.fixture;
    let output = fixture.output_id();
    let drawn = Drawn::of(fixture.state(), output, id);
    let state = fixture.state();
    let sampled = state
        .decoration_drawn(id, now)
        .expect("a tree's decoration");
    let radius = sampled
        .revision
        .scene_with(sampled.motion.as_ref().expect("the radius is springing"))
        .client_radii();
    let radii = Radii::from_logical(radius, drawn.out.scale());
    assert_eq!(
        sampled.revision.scene().client_radii(),
        [0.0; 4],
        "square at rest"
    );
    assert!(
        radii.0[3] > 2.0,
        "the corner's pixel is cut on the way: {radii:?}"
    );
    drawn.submit(fixture.state_mut(), id, radii, 1);
    let corner = drawn.corner();
    fixture.pointer_at(corner.x(), corner.y());
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let hit = fixture.state().hit(corner);
    assert!(
        matches!(hit, Some(Hit::Decoration(w, Part::Edge(Edge::BottomLeft))) if w == id),
        "the seat's hit is the frame's band: {hit:?}"
    );
    let hovered = fixture.state().decoration_hovered(id);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let resizing = client.is_resizing(top);
    fixture.button(BTN_LEFT, false);
    assert!(
        !hovered.is_empty() && resizing,
        "the decoration is hovered there ({hovered:?}) and its press resizes ({resizing})"
    );
}

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("a time")
}

/// The host sets window `id` to `state`; its client takes the configure at the size it asks.
fn set_state(
    hosted: &mut Hosted,
    client: &mut TestClient,
    top: ClientToplevel,
    id: WindowId,
    state: WindowState,
) {
    hosted.send(vec![Command::SetState {
        id: bridge::policy_window(id),
        state,
        transition: None,
    }]);
    hosted.fixture.settle(&mut [&mut *client]).expect("settled");
    let size = client.configures(top).last().expect("a configure").1.size;
    let size = if size == (0, 0) { (64, 48) } else { size };
    client
        .ack_configure_and_attach_shm(
            top,
            ShmContents::White {
                width: size.0,
                height: size.1,
            },
        )
        .expect("taken");
    hosted.fixture.settle(&mut [client]).expect("settled");
}
