// SPDX-License-Identifier: GPL-3.0-or-later
//! Pens and fingers on virtual outputs and beside them (ADR-051): each is on the output that its
//! device was put on as it came down. Once that is gone it does nothing more, and what lies at
//! its place on another desk has none of it.

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use smithay::backend::input::{TabletToolCapabilities, TabletToolDescriptor, TabletToolType};

use super::belonging_tests::{
    assert_only_on, bind_outputs, drawn_window, point_at, set_mode, settle, take_size,
};
use super::desk_tests::{NAME, area, come, go, holds, rect_of, send, window_at};
use crate::config::parse;
use crate::input::tablet::{TabletInfo, ToolAction, ToolAxes, ToolEvent};
use crate::input::touch::{FingerAction, FingerChange, TouchFrame};
use crate::input::{DeviceId, DeviceInfo, InputEvent};
use crate::output::configure::HeadId;
use crate::testkit::client::{ClientToplevel, TestClient, ToolSaid, TouchSaid};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;
use crate::wm::interactive::Interaction;
use crate::wm::ops::WindowMode;
use crate::wm::{Desk, WindowId};

const DEVICE: DeviceId = DeviceId(5);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Kind {
    Pen,
    /// It goes on from where it is, as a mouse does.
    RelativePen,
    Finger,
}

/// A pen or a finger, on its device.
struct Hand {
    kind: Kind,
    /// What the device spans on the desktop.
    spans: Rect<f64, GlobalLogical>,
    at: Point<f64, GlobalLogical>,
    /// How far it went since its last event.
    went: [f64; 2],
    time_us: u64,
}

impl Hand {
    /// On a device that is put on `output`, which `spans` there.
    fn new(
        fixture: &mut Fixture,
        kind: Kind,
        (output, spans): (&str, Rect<f64, GlobalLogical>),
    ) -> Self {
        let mut device = DeviceInfo::new(DEVICE, "a device");
        if kind == Kind::Finger {
            device.touch = true;
        } else {
            device.tablet = Some(TabletInfo::default());
        }
        let hand = Self {
            kind,
            spans,
            at: Point::new(0.0, 0.0),
            went: [0.0; 2],
            time_us: 1_000_000,
        };
        hand.put_on(fixture, output);
        fixture.inject(InputEvent::DeviceAdded(device));
        hand
    }

    /// The configuration puts its device on `output`.
    fn put_on(&self, fixture: &mut Fixture, output: &str) {
        let (table, more) = match self.kind {
            Kind::Pen => ("tablet", ""),
            Kind::RelativePen => ("tablet", "relative = true\n"),
            Kind::Finger => ("touch", ""),
        };
        let config = parse(&format!("[input.{table}]\noutput = '{output}'\n{more}"));
        fixture.use_config(config.expect("valid"));
    }

    fn does(&mut self, fixture: &mut Fixture, tool: ToolAction, finger: FingerAction) {
        self.time_us += 1_000;
        fixture.inject(if self.kind == Kind::Finger {
            InputEvent::Touch(TouchFrame {
                screen: DEVICE,
                changes: vec![FingerChange {
                    slot: 0,
                    action: finger,
                }],
                time_us: self.time_us,
            })
        } else {
            InputEvent::Tablet(Box::new(ToolEvent {
                tablet: DEVICE,
                tool: TabletToolDescriptor {
                    tool_type: TabletToolType::Pen,
                    hardware_serial: 1,
                    hardware_id_wacom: 0,
                    capabilities: TabletToolCapabilities::all(),
                },
                action: tool,
                at: self.place(),
                delta: std::mem::take(&mut self.went),
                axes: ToolAxes::default(),
                wheel: (0.0, 0),
                time_us: self.time_us,
            }))
        });
    }

    /// Where it is on its device.
    fn place(&self) -> [f64; 2] {
        [
            (self.at.x() - self.spans.left()) / self.spans.width(),
            (self.at.y() - self.spans.top()) / self.spans.height(),
        ]
    }

    /// Comes down at `at` of the desktop.
    fn down(&mut self, fixture: &mut Fixture, at: Point<f64, GlobalLogical>) {
        self.at = at;
        let place = self.place();
        self.does(fixture, ToolAction::Tip(true), FingerAction::Down(place));
    }

    fn by(&mut self, fixture: &mut Fixture, x: f64, y: f64) {
        self.at = Point::new(self.at.x() + x, self.at.y() + y);
        self.went = [x, y];
        let place = self.place();
        self.does(fixture, ToolAction::Axis, FingerAction::Motion(place));
    }

    fn up(&mut self, fixture: &mut Fixture) {
        self.does(fixture, ToolAction::Tip(false), FingerAction::Up);
    }
}

fn beside(corner: Point<f64, GlobalLogical>) -> Point<f64, GlobalLogical> {
    Point::new(corner.x() + 10.0, corner.y() + 10.0)
}

/// What a window that a hand moves has yet to take a size for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Asked {
    Nothing,
    Resize,
    /// Its maximize ends as the hand takes it along.
    Restore,
}

/// Window `id`, on a virtual output, is asked for a size that the hand finds not taken.
fn ask(fixture: &mut Fixture, of: (&mut TestClient, ClientToplevel, WindowId), asked: Asked) {
    let (app, toplevel, id) = of;
    match asked {
        Asked::Nothing => {}
        Asked::Resize => {
            let state = fixture.state_mut();
            state.resize_window(id, (200.0, 150.0)).expect("asked");
        }
        Asked::Restore => {
            set_mode(fixture, id, WindowMode::Maximized);
            take_size(fixture, app, toplevel);
        }
    }
}

/// A client takes the size it was asked for, or not in time, once a pen or a finger has its window
/// elsewhere on the virtual output, held there or let go: that is where it is.
#[test]
fn a_size_taken_late_leaves_a_window_where_the_hand_took_it() {
    let kinds = [Kind::Pen, Kind::RelativePen, Kind::Finger];
    let asks = kinds.map(|kind| [(kind, Asked::Resize), (kind, Asked::Restore)]);
    let ways = [(true, true), (true, false), (false, true), (false, false)];
    let asks = asks.into_iter().flatten();
    for ((kind, asked), (held, answers)) in asks.flat_map(|ask| ways.map(|way| (ask, way))) {
        let case = format!("{kind:?}, {asked:?}, held: {held}, answers: {answers}");
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
        app.take_touch().expect("the fingers");
        let (_, made) = come(&mut fixture);
        bind_outputs(&mut fixture, &mut app);
        send(&mut fixture, window);
        let shared = area(&fixture, made);
        let mut hand = Hand::new(&mut fixture, kind, (NAME, shared));
        fixture.settle(&mut [&mut app]).expect("settled");
        ask(&mut fixture, (&mut app, toplevel, window), asked);
        let on_it = beside(rect_of(&fixture, window).origin());
        let (x, y) = (on_it.x() - shared.left(), on_it.y() - shared.top());
        point_at(&mut fixture, made, x, y);
        hand.down(&mut fixture, on_it);
        let state = fixture.state_mut();
        assert!(state.begin_interactive(window, Interaction::Move, BTN_LEFT));
        hand.by(&mut fixture, 300.0, 200.0);
        if !held {
            hand.up(&mut fixture);
        }
        let there = rect_of(&fixture, window);

        settle(&mut fixture, answers.then_some((&mut app, toplevel)));

        assert_only_on(&mut fixture, window, Some(made));
        let rect = rect_of(&fixture, window);
        assert!(rect.contains_point(hand.at), "{case}: {rect:?}");
        if asked == Asked::Resize {
            assert_eq!(rect.origin(), there.origin(), "{case}");
            assert_eq!(rect.width() == 200.0, answers, "{case}: {rect:?}");
        }
        if held {
            hand.by(&mut fixture, 5.0, 7.0);
            let on = Point::new(rect.left() + 5.0, rect.top() + 7.0);
            assert_eq!(rect_of(&fixture, window).origin(), on, "{case}: it goes on");
            hand.up(&mut fixture);
            assert_only_on(&mut fixture, window, Some(made));
        }
    }
}

/// The virtual output goes while a pen or a finger moves a window there, and another comes in its
/// place: neither the window nor the pointer goes on that one, whatever the hand does until it is
/// lifted, and whenever the client takes a size it was asked for before.
#[test]
fn a_window_moved_by_a_hand_whose_virtual_output_went_goes_to_no_later_one() {
    let kinds = [Kind::Pen, Kind::RelativePen, Kind::Finger];
    let hands = kinds.map(|kind| [NAME, "focused"].map(|output| (kind, output)));
    let asks = [
        (Asked::Nothing, false),
        (Asked::Resize, false),
        (Asked::Resize, true),
        (Asked::Restore, false),
        (Asked::Restore, true),
    ];
    for (kind, output) in hands.into_iter().flatten() {
        for (asked, answers_held) in asks {
            let case = format!("{kind:?} on {output}, {asked:?}, answers held: {answers_held}");
            let mut fixture = Fixture::new().expect("a fixture");
            let (mut app, toplevel, window) = drawn_window(&mut fixture, 100.0, 100.0);
            app.take_touch().expect("the fingers");
            let monitor = fixture.output_id();
            let (first, made) = come(&mut fixture);
            bind_outputs(&mut fixture, &mut app);
            send(&mut fixture, window);
            ask(&mut fixture, (&mut app, toplevel, window), asked);
            let shared = area(&fixture, made);
            let mut hand = Hand::new(&mut fixture, kind, (output, shared));
            fixture.settle(&mut [&mut app]).expect("settled");
            let on_it = beside(rect_of(&fixture, window).origin());
            if kind == Kind::RelativePen {
                let (x, y) = (on_it.x() - shared.left(), on_it.y() - shared.top());
                point_at(&mut fixture, made, x, y);
            }
            hand.down(&mut fixture, on_it);
            assert!(fixture.state().shows_pointer(made), "{case}");
            let state = fixture.state_mut();
            assert!(state.begin_interactive(window, Interaction::Move, BTN_LEFT));
            hand.by(&mut fixture, 40.0, 30.0);
            assert_only_on(&mut fixture, window, Some(made));

            go(&mut fixture, first);
            let (_, next) = come(&mut fixture);
            assert_eq!(area(&fixture, next), shared, "it lies where the first did");
            let mut stays = rect_of(&fixture, window);
            for step in 0..4 {
                if step < 3 {
                    hand.by(&mut fixture, 3.0, 2.0);
                } else {
                    hand.up(&mut fixture);
                }
                assert_only_on(&mut fixture, window, Some(monitor));
                assert!(!fixture.state().shows_pointer(next), "{case}, {step}");
                assert_eq!(rect_of(&fixture, window), stays, "{case}, {step}");
                if step == 1 && answers_held {
                    take_size(&mut fixture, &mut app, toplevel);
                    assert_only_on(&mut fixture, window, Some(monitor));
                    stays = rect_of(&fixture, window);
                }
            }
            if asked != Asked::Nothing && !answers_held {
                take_size(&mut fixture, &mut app, toplevel);
                assert_only_on(&mut fixture, window, Some(monitor));
            }
            let rect = rect_of(&fixture, window);
            let seen = rect.intersection(&area(&fixture, monitor));
            let seen = seen.expect("on the monitor");
            assert!(
                seen.width() >= 32.0 && seen.height() >= 32.0,
                "{case}: {rect:?}"
            );
            let state = fixture.state();
            assert!(state.input.buttons().is_empty(), "{case}");
            assert!(!state.interactive.is_active(), "{case}");

            // What the hand does next is anew.
            if kind != Kind::RelativePen {
                hand.put_on(&mut fixture, "VIRTUAL-2");
                hand.down(&mut fixture, on_it);
                assert!(fixture.state().shows_pointer(next), "{case}");
                hand.up(&mut fixture);
            }
        }
    }
}

/// A monitor that comes moves the virtual output on: a pen that moves the pointer as a mouse does
/// goes on there, with the window it moves.
#[test]
fn a_pen_goes_on_where_its_virtual_output_went() {
    for moves in [false, true] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut app, _, window) = drawn_window(&mut fixture, 100.0, 100.0);
        let (_, made) = come(&mut fixture);
        send(&mut fixture, window);
        let was = area(&fixture, made);
        let mut hand = Hand::new(&mut fixture, Kind::RelativePen, (NAME, was));
        fixture.settle(&mut [&mut app]).expect("settled");
        let on_it = beside(rect_of(&fixture, window).origin());
        let (x, y) = (on_it.x() - was.left(), on_it.y() - was.top());
        point_at(&mut fixture, made, x, y);
        if moves {
            hand.down(&mut fixture, on_it);
            let state = fixture.state_mut();
            assert!(state.begin_interactive(window, Interaction::Move, BTN_LEFT));
        }
        hand.by(&mut fixture, 40.0, 30.0);
        let monitor = area(&fixture, fixture.output_id());
        let beside_it = Point::new(monitor.right() as i32, 0);
        let mode = Size::new(3840, 2160).expect("a size");
        let frame = OutputFrame::new(beside_it, mode, Scale120::ONE, Transform::Normal);
        fixture.plug_output("fixture-2", frame.expect("a frame"), HeadId(7));
        fixture.follow_virtual_outputs();
        assert!(area(&fixture, made).left() > was.right(), "it moved on");
        let (from, held) = (
            fixture.state().pointer_location(),
            rect_of(&fixture, window),
        );

        hand.by(&mut fixture, 3.0, 2.0);

        assert!(fixture.state().shows_pointer(made), "{moves}");
        let went = fixture.state().pointer_location().x() - from.x();
        assert!((went - 3.0).abs() < 0.01, "{moves}: {went}");
        assert_only_on(&mut fixture, window, Some(made));
        let went = rect_of(&fixture, window).left() - held.left();
        assert_eq!(went.round(), if moves { 3.0 } else { 0.0 });
    }
}

/// A pen that moves the pointer as a mouse does goes on from where the pointer went as the
/// virtual output did: it is not at the monitor's place nearest to where it was.
#[test]
fn a_pen_goes_on_with_the_pointer_when_its_virtual_output_goes() {
    let mut fixture = Fixture::new().expect("a fixture");
    let monitor = fixture.output_id();
    let edge = area(&fixture, monitor).right() - 64.0;
    let (mut app, _, window) = drawn_window(&mut fixture, edge, 100.0);
    assert_eq!(rect_of(&fixture, window).left(), edge);
    app.take_tablets().expect("the pens");
    let (first, made) = come(&mut fixture);
    let was = area(&fixture, made);
    let mut hand = Hand::new(&mut fixture, Kind::RelativePen, (NAME, was));
    fixture.settle(&mut [&mut app]).expect("settled");
    point_at(&mut fixture, made, 300.0, 110.0);
    hand.by(&mut fixture, 4.0, 3.0);
    assert!(fixture.state().shows_pointer(made));

    go(&mut fixture, first);
    hand.by(&mut fixture, 3.0, 2.0);

    assert!(fixture.state().shows_pointer(monitor));
    let at = fixture.state().pointer_location();
    assert!((at.x() - 307.0).abs() < 0.01, "{at:?}");
    fixture.settle(&mut [&mut app]).expect("settled");
    assert_eq!(app.take_tool_events(), []);
}

/// A client that has the pen or the finger itself hears only that it went up.
#[test]
fn a_client_hears_of_a_hand_whose_virtual_output_went_only_that_it_went_up() {
    for kind in [Kind::Pen, Kind::Finger] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut app, _, window) = drawn_window(&mut fixture, 100.0, 100.0);
        app.take_touch().expect("the fingers");
        app.take_tablets().expect("the pens");
        let (first, made) = come(&mut fixture);
        send(&mut fixture, window);
        let shared = area(&fixture, made);
        let mut hand = Hand::new(&mut fixture, kind, (NAME, shared));
        fixture.settle(&mut [&mut app]).expect("settled");
        let on_it = beside(rect_of(&fixture, window).origin());
        hand.down(&mut fixture, on_it);
        hand.by(&mut fixture, 5.0, 5.0);
        let mut told = |fixture: &mut Fixture| {
            fixture.settle(&mut [&mut app]).expect("settled");
            let tools = app.take_tool_events().into_iter().map(|(_, said)| said);
            let tools = tools.filter(|said| *said != ToolSaid::Frame);
            let fingers = app.take_touch_events().into_iter();
            let fingers = fingers.filter(|said| *said != TouchSaid::Frame);
            (tools.collect::<Vec<_>>(), fingers.collect::<Vec<_>>())
        };
        let (mut tools, fingers) = told(&mut fixture);
        assert_ne!(tools.is_empty(), fingers.is_empty(), "{kind:?}");

        go(&mut fixture, first);
        come(&mut fixture);
        // As for a commit.
        fixture.state_mut().refresh_pointer();
        hand.by(&mut fixture, 5.0, 5.0);
        assert_eq!(told(&mut fixture), (vec![], vec![]), "{kind:?}");
        hand.up(&mut fixture);
        let (lifted, fingers) = told(&mut fixture);
        if kind == Kind::Pen {
            let was = tools.pop().expect("it moved");
            assert!(matches!(was, ToolSaid::Motion(..)), "{was:?}");
            // Smithay says what is pressed and where the tool is as it goes up.
            let up = [ToolSaid::Pressure(0), ToolSaid::Up, was];
            assert_eq!(lifted[..3], up);
            assert_eq!(lifted[3..], [ToolSaid::ProximityOut]);
            assert_eq!(fingers, []);
        } else {
            assert!(matches!(fingers[..], [TouchSaid::Up(_)]), "{fingers:?}");
            assert_eq!(lifted, []);
        }
    }
}

/// A monitor just came over a virtual output, which is yet to make way: a hand on the monitors is
/// on their window at a place where the virtual output has one too, and a hand on that is on its
/// own; whether the clients take the pen and the finger themselves or not.
#[test]
fn a_hand_reaches_only_the_desk_its_device_is_on() {
    let hands = [Kind::Pen, Kind::Finger].map(|kind| [(kind, false), (kind, true)]);
    for (kind, native) in hands.into_iter().flatten() {
        for output in ["layout", "fixture-2", NAME] {
            let case = format!("{kind:?} on {output}, native: {native}");
            let mut fixture = Fixture::new().expect("a fixture");
            let (_other, window) = window_at(&mut fixture, 100.0, 100.0);
            let (mut one, shared) = window_at(&mut fixture, 400.0, 100.0);
            let (_, made) = come(&mut fixture);
            send(&mut fixture, shared);
            let corner = area(&fixture, made).origin();
            let frame = OutputFrame::new(
                Point::new(corner.x() as i32 - 100, 0),
                Size::new(2560, 1440).expect("a size"),
                Scale120::ONE,
                Transform::Normal,
            );
            let frame = frame.expect("a frame");
            let wide = fixture.plug_output("fixture-2", frame, HeadId(7));
            let over = rect_of(&fixture, shared);
            let (mut two, beneath) = window_at(&mut fixture, over.left(), over.top());
            assert_eq!(rect_of(&fixture, beneath), over);
            assert!(holds(area(&fixture, wide), over), "{over:?}");
            fixture.state_mut().focus_and_raise(window);
            if native {
                for client in [&mut one, &mut two] {
                    client.take_touch().expect("the fingers");
                    client.take_tablets().expect("the pens");
                }
            }
            let on_virtual = output == NAME;
            let spans = match output {
                "layout" => {
                    let areas = fixture.state().areas_of(Desk::Monitors);
                    let (first, last) = (areas[0], areas[1]);
                    let bottom = first.bottom().max(last.bottom());
                    let all = Rect::from_edges(first.left(), 0.0, last.right(), bottom);
                    all.expect("a rect")
                }
                NAME => area(&fixture, made),
                _ => area(&fixture, wide),
            };
            let mut hand = Hand::new(&mut fixture, kind, (output, spans));
            fixture.settle(&mut [&mut one, &mut two]).expect("settled");

            hand.down(&mut fixture, beside(over.origin()));
            let state = fixture.state();
            assert_eq!(state.shows_pointer(made), on_virtual, "{case}");
            assert_eq!(state.shows_pointer(wide), !on_virtual, "{case}");
            hand.up(&mut fixture);
            let pressed = if on_virtual { shared } else { beneath };
            let focus = fixture.state().windows().focus();
            assert_eq!(focus, Some(pressed), "{case}");
            fixture.settle(&mut [&mut one, &mut two]).expect("settled");
            let heard = [one, two].map(|mut client| {
                !client.take_tool_events().is_empty() || !client.take_touch_events().is_empty()
            });
            let own = native && on_virtual;
            assert_eq!(heard, [own, native && !own], "{case}");
        }
    }
}
