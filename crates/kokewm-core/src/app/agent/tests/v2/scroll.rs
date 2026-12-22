// SPDX-License-Identifier: GPL-3.0-or-later
//! A scroll as an app gets it: how many frames, how far in all, and how it ends.
use wayland_client::protocol::wl_pointer::{Axis, AxisSource};

use super::*;
use crate::testkit::client::{PointerFrame, SeatChoice};

const SEATS: [&str; 2] = ["existing", "separate"];
const AXES: [Axis; 2] = [Axis::HorizontalScroll, Axis::VerticalScroll];

struct Wheel {
    rig: Rig,
    client: TestClient,
    peer: u64,
    epoch: u64,
}

impl Wheel {
    /// An agent on the window of an app with wl_seats of `version`.
    fn new(seat: &str, version: u32) -> Self {
        Self::with(seat, version, Rig::agent)
    }

    fn with(seat: &str, version: u32, connect: impl FnOnce(&mut Rig) -> u64) -> Self {
        let mut rig = Rig::new();
        let mut client = rig.f.connect_with_seat_version(version).unwrap();
        client.choose_seats(SeatChoice::Each);
        rig.f.map_toplevel(&mut client).unwrap();
        let s = rig.state();
        s.publish_toplevels();
        let window = s.windows.world().stack[0];
        let list = s.toplevel_list();
        let name = list.identifier(list.id_of(window).unwrap());
        let peer = connect(&mut rig);
        done(
            &mut rig,
            peer,
            json!({"op":"request","window":name,"seat":seat}),
        );
        rig.allow();
        for _ in 0..3 {
            rig.events(&mut client);
        }
        rig.state().agent_tick();
        let grant = grant_of(&rig.state().agent, peer).clone();
        assert_eq!(json!(grant.access.seat()), seat);
        Self {
            rig,
            client,
            peer,
            epoch: grant.epoch,
        }
    }

    fn command(&self, op: &str, mut fields: Value) -> Value {
        fields["op"] = op.into();
        fields["epoch"] = self.epoch.into();
        fields
    }

    /// The pointer goes to the window, so that a scroll alone is all that comes after.
    fn enter(&mut self) {
        let enter = self.command("move", json!({"x":6,"y":6}));
        done(&mut self.rig, self.peer, enter);
        self.received();
    }

    fn received(&mut self) -> (Vec<SeatEvent>, Vec<PointerFrame>) {
        let events = self.rig.events(&mut self.client);
        (events, self.client.take_pointer_frames())
    }

    fn scroll(&mut self, op: &str, fields: Value) -> (Vec<SeatEvent>, Vec<PointerFrame>) {
        let command = self.command(op, fields);
        done(&mut self.rig, self.peer, command);
        self.received()
    }
}

/// `command` is taken, in the version its connection speaks.
fn done(rig: &mut Rig, peer: u64, command: Value) {
    if rig.state().agent.peers[&peer].v2 {
        return rig.done(peer, command);
    }
    let reply = rig.state().agent_answer(peer, command);
    assert_eq!(reply["ok"], true, "{reply}");
}

/// How far `events` scroll, right and down.
fn sum(events: &[SeatEvent]) -> (f64, f64) {
    events.iter().fold((0., 0.), |(x, y), event| match *event {
        SeatEvent::Axis {
            horizontal: true,
            value,
        } => (x + value, y),
        SeatEvent::Axis {
            horizontal: false,
            value,
        } => (x, y + value),
        _ => (x, y),
    })
}

fn scrolls(frame: &PointerFrame) -> bool {
    (frame.events.iter()).any(|e| matches!(e, SeatEvent::Axis { .. }))
}

fn stops(frame: &PointerFrame) -> Vec<Axis> {
    let stop = |e: &SeatEvent| match *e {
        SeatEvent::AxisStop(axis) => Some(axis),
        _ => None,
    };
    frame.events.iter().filter_map(stop).collect()
}

/// An app may take each event for a page at most, so a long scroll comes as several.
#[test]
fn a_long_scroll_comes_in_steps_that_add_up_to_it() {
    for (seat, op) in SEATS
        .into_iter()
        .flat_map(|s| [(s, "scroll"), (s, "scroll_at")])
    {
        let mut wheel = Wheel::new(seat, 9);
        for ((dx, dy), steps) in [
            ((0., 15.), 1),
            ((0., 15.5), 2),
            ((0., 60.), 4),
            ((0., 100.), 7),
            ((-100., 7.25), 7),
            ((0.0625, -600.), 40),
            ((0., -2400.), 64),
        ] {
            wheel.enter();
            let fields = match op {
                "scroll" => json!({"x":dx,"y":dy}),
                _ => json!({"x":6,"y":6,"dx":dx,"dy":dy}),
            };
            let (events, frames) = wheel.scroll(op, fields);
            let case = format!("{seat} {op} {dx} {dy}: {frames:?}");
            assert_eq!(sum(&events), (dx, dy), "{case}");
            let moving: Vec<_> = frames.iter().filter(|f| scrolls(f)).collect();
            assert_eq!(moving.len(), steps, "{case}");
            for frame in &moving {
                let (x, y) = sum(&frame.events);
                let even = |part: f64, all: f64| (part - all / steps as f64).abs() <= 1. / 256.;
                assert!(even(x, dx) && even(y, dy), "{case}");
                let source = SeatEvent::AxisSource(AxisSource::Continuous);
                assert_eq!(frame.events.iter().filter(|e| **e == source).count(), 1);
            }
            // A toolkit makes a fling of what moves within a time before the stop.
            let times: Vec<_> = frames.iter().flat_map(|f| &f.axis_times).collect();
            assert!(times.windows(2).all(|t| t[0] == t[1]), "{case}");

            let ends: Vec<_> = frames.iter().map(stops).filter(|s| !s.is_empty()).collect();
            if seat == "separate" {
                assert_eq!(ends, [[]; 0], "{case}");
                continue;
            }
            let moved = [dx, dy].into_iter().zip(AXES).filter(|(by, _)| *by != 0.);
            assert_eq!(ends, [moved.map(|(_, axis)| axis).collect::<Vec<_>>()]);
            let last = frames.last().unwrap();
            assert!(!stops(last).is_empty() && !scrolls(last), "{case}");
        }
    }
}

#[test]
fn a_version_1_scroll_comes_in_steps_too() {
    for seat in SEATS {
        let mut wheel = Wheel::with(seat, 9, |rig| rig.state().agent_connect(70).unwrap());
        wheel.enter();
        let (events, frames) = wheel.scroll("scroll", json!({"x":0,"y":-100}));
        assert_eq!(sum(&events), (0., -100.));
        assert_eq!(frames.iter().filter(|f| scrolls(f)).count(), 7, "{seat}");
        let unit = wheel.command("scroll", json!({"x":0,"y":1,"unit":"notch"}));
        let reply = wheel.rig.state().agent_answer(wheel.peer, unit);
        assert_eq!(reply["ok"], false, "{reply}");
    }
}

/// The events of one notch on `axis`, by the version of the app's wl_pointer.
fn notch(version: u32, axis: usize, forth: bool) -> Vec<SeatEvent> {
    use wayland_client::protocol::wl_pointer::AxisRelativeDirection::Identical;
    let sign = if forth { 1 } else { -1 };
    let mut events = Vec::new();
    if version >= 5 {
        events.push(SeatEvent::AxisSource(AxisSource::Wheel));
    }
    match version {
        8.. => events.push(SeatEvent::AxisValue120(AXES[axis], sign * 120)),
        5.. => events.push(SeatEvent::AxisDiscrete(AXES[axis], sign)),
        _ => {}
    }
    if version >= 9 {
        events.push(SeatEvent::AxisRelativeDirection(AXES[axis], Identical));
    }
    events.push(SeatEvent::Axis {
        horizontal: axis == 0,
        value: f64::from(sign * 15),
    });
    events
}

#[test]
fn notches_come_as_a_wheel_turns_by_the_version_of_the_pointer() {
    for (seat, version) in (SEATS.into_iter()).flat_map(|s| [4, 5, 7, 8, 9].map(|v| (s, v))) {
        let mut wheel = Wheel::new(seat, version);
        wheel.enter();
        let turned = [
            notch(version, 0, false),
            notch(version, 0, false),
            notch(version, 1, true),
            notch(version, 1, true),
            notch(version, 1, true),
        ];
        for (op, fields) in [
            ("scroll", json!({"x":-2,"y":3,"unit":"notch"})),
            (
                "scroll_at",
                json!({"x":6,"y":6,"dx":-2.0,"dy":3.0,"unit":"notch"}),
            ),
        ] {
            wheel.enter();
            let (events, frames) = wheel.scroll(op, fields);
            let case = format!("{seat} {op} version {version}");
            let of_wheel = |e: &SeatEvent| !matches!(e, SeatEvent::Motion { .. });
            let wheel_events: Vec<_> = events.into_iter().filter(of_wheel).collect();
            assert_eq!(wheel_events, turned.concat(), "{case}");
            if version >= 5 {
                let of_scroll = |f: &PointerFrame| scrolls(f).then(|| f.events.clone());
                let frames: Vec<_> = frames.iter().filter_map(of_scroll).collect();
                assert_eq!(frames, turned, "{case}");
            }
        }
    }
}

#[test]
fn a_scroll_that_is_no_such_thing_sends_nothing() {
    for seat in SEATS {
        let mut wheel = Wheel::new(seat, 9);
        wheel.enter();
        for (x, y, unit) in [
            (json!(0), json!(0), json!("pixel")),
            (json!(0), json!(0), json!("notch")),
            (json!(0), json!(1.5), json!("notch")),
            (json!(65), json!(0), json!("notch")),
            (json!(1), json!(-65), json!("notch")),
            (json!(0), json!(1), json!("page")),
        ] {
            let at = json!({"x":6,"y":6,"dx":x,"dy":y,"unit":unit});
            for (op, fields) in [
                ("scroll", json!({"x":x,"y":y,"unit":unit})),
                ("scroll_at", at),
            ] {
                let command = wheel.command(op, fields);
                let case = format!("{seat} {command}");
                assert_eq!(
                    wheel.rig.code(wheel.peer, command),
                    "invalid_request",
                    "{case}"
                );
                assert_eq!(wheel.received(), (vec![], vec![]), "{case}");
            }
        }
        let most = json!({"x":64,"y":-64,"unit":"notch"});
        let (events, frames) = wheel.scroll("scroll", most);
        assert_eq!(sum(&events), (960., -960.));
        assert_eq!(frames.len(), 128);
        assert!(frames.iter().all(scrolls));
    }
}
