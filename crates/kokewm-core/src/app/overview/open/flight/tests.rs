// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: a lifted window's map and a thumbnail's flight to its tile (m8-plan 3.3; J-8441).

use std::time::Duration;

use koke_geom::{Homography, OutputPhysical, Point, Rect, Size};
use koke_time::MonoTime;

use super::{AT_ITS_TILE, Corners, Flight, Flights, MAX_FLIGHTS, MAX_START_RATE, lifted, onto};
use crate::wm::WindowId;

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(1_000 + ms))
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, OutputPhysical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

fn corners(r: Rect<f64, OutputPhysical>) -> Corners {
    [
        Point::new(r.left(), r.top()),
        Point::new(r.right(), r.top()),
        Point::new(r.right(), r.bottom()),
        Point::new(r.left(), r.bottom()),
    ]
}

fn w(n: u32) -> WindowId {
    WindowId::from_parts(n, 0)
}

fn near(a: Point<f64, OutputPhysical>, b: Point<f64, OutputPhysical>) -> bool {
    (a.x() - b.x()).abs() < 1e-6 && (a.y() - b.y()).abs() < 1e-6
}

/// Where `map` draws `r`'s corners.
fn drawn(
    map: &Homography<OutputPhysical, OutputPhysical>,
    r: Rect<f64, OutputPhysical>,
) -> Corners {
    corners(r).map(|p| map.map(p).expect("in front"))
}

/// The window, as its group's layout has it on the output (before a tile's map).
fn window() -> Rect<f64, OutputPhysical> {
    rect(200.0, 100.0, 400.0, 300.0)
}

/// m8-plan 3.3: the lifted window is its tile's map moved by the pointer's way, so the point
/// the press held stays under the pointer.
#[test]
fn a_lifted_window_is_its_tile_s_map_moved_by_the_pointer() {
    let tile = Homography::<OutputPhysical, OutputPhysical>::from_rows([
        [0.25, 0.0, 40.0],
        [0.0, 0.25, 30.0],
        [0.0, 0.0, 1.0],
    ]);
    let held = Point::new(260.0, 140.0);
    let under = tile.map(held).expect("drawn");
    let pointer = Point::new(700.0, 420.0);
    let map = lifted(&tile, (pointer.x() - under.x(), pointer.y() - under.y()));
    assert!(
        near(map.map(held).expect("drawn"), pointer),
        "held under the pointer"
    );
    let corner = tile.map(Point::new(200.0, 100.0)).expect("drawn");
    assert!(near(
        map.map(Point::new(200.0, 100.0)).expect("drawn"),
        Point::new(
            corner.x() + pointer.x() - under.x(),
            corner.y() + pointer.y() - under.y()
        )
    ));
}

/// J-8441: a flight starts where the window was let go (p = 0: the release's corners) and is
/// at its tile at p = 1, where it lands; between two tiles a translation apart (the default
/// expo's) every frame's map is that translation's part of the way, no more. A window let go
/// where its tile draws it (within half a pixel) has nothing to fly.
#[test]
fn a_flight_starts_at_the_drop_and_lands_on_its_tile() {
    assert_eq!(AT_ITS_TILE, 0.5);
    let from = corners(rect(600.0, 300.0, 100.0, 75.0));
    let to = corners(rect(950.0, 120.0, 100.0, 75.0));
    let flight = Flight::new(w(1), 0, from, to, [0.0, 0.0], at(0)).expect("a flight");
    let start = flight.map_at(window(), &to, at(0)).expect("drawn");
    for (a, b) in drawn(&start, window()).into_iter().zip(from) {
        assert!(near(a, b), "at the drop: {a:?} {b:?}");
    }
    for ms in [16, 50, 120, 300] {
        let map = flight.map_at(window(), &to, at(ms)).expect("drawn");
        let [[a, b, tx], [c, d, ty], [g, h, i]] = map.rows();
        let dx = tx - (600.0 - 200.0 * 0.25);
        assert!(
            (a - 0.25).abs() < 1e-9 && b.abs() < 1e-9 && c.abs() < 1e-9,
            "{ms}: {:?}",
            map.rows()
        );
        assert!((d - 0.25).abs() < 1e-9 && g.abs() < 1e-12 && h.abs() < 1e-12);
        assert!((i - 1.0).abs() < 1e-9);
        let p = dx / 350.0;
        assert!(p > 0.0 && p < 1.0, "{ms}: on its way: {p}");
        assert!(
            ((ty - (300.0 - 100.0 * 0.25)) - p * -180.0).abs() < 1e-6,
            "{ms}: the same part of the way down: {:?}",
            map.rows()
        );
    }
    assert!(!flight.landed(at(50)));
    assert!(flight.landed(at(3_000)), "landed");
    let end = flight.map_at(window(), &to, at(3_000)).expect("drawn");
    for (a, b) in drawn(&end, window()).into_iter().zip(to) {
        assert!(near(a, b), "p = 1 at its tile: {a:?} {b:?}");
    }
    assert_eq!(flight.corners_at(&to, at(3_000)), to, "exactly its tile");
    let near_to = to.map(|p| Point::new(p.x() + 0.3, p.y() - 0.2));
    assert_eq!(
        Flight::new(w(1), 0, near_to, to, [800.0, 0.0], at(0)),
        None,
        "let go at its tile: nothing to fly"
    );
}

/// J-8441: between a small flat tile and a large one in perspective the corners go each its
/// part of the way: every frame's map draws the window's corners on them, so the flight is
/// continuous where a translation alone would jump.
#[test]
fn quads_of_other_sizes_and_perspectives_connect() {
    let from = corners(rect(100.0, 600.0, 80.0, 60.0));
    let to = [
        Point::new(900.0, 100.0),
        Point::new(1500.0, 160.0),
        Point::new(1500.0, 540.0),
        Point::new(900.0, 600.0),
    ];
    let flight = Flight::new(w(1), 0, from, to, [0.0, 0.0], at(0)).expect("a flight");
    let mut before = from;
    for ms in (0..=1_500).step_by(4) {
        let now = flight.corners_at(&to, at(ms));
        let map = flight
            .map_at(window(), &to, at(ms))
            .expect("drawn all the way");
        for (a, b) in drawn(&map, window()).into_iter().zip(now) {
            assert!(near(a, b), "{ms}: on its corners: {a:?} {b:?}");
        }
        for (a, b) in now.iter().zip(before) {
            let step = (a.x() - b.x()).hypot(a.y() - b.y());
            assert!(step < 60.0, "{ms}: no jump: {step}");
        }
        before = now;
    }
    let half = flight.map_at(window(), &to, at(60)).expect("drawn");
    assert!(!half.is_affine(), "a perspective on the way");
    for (a, b) in drawn(&half, window()).into_iter().zip(to) {
        assert!(!near(a, b), "on its way");
    }
}

/// J-8441: a corner that is not finite places the window at once (no flight), and so do
/// corners no homography draws the window onto: a bow tie (its back), corners on a line (no
/// area), a corner on the line at infinity.
#[test]
fn what_cannot_be_drawn_places_at_once() {
    let good = corners(rect(10.0, 10.0, 100.0, 75.0));
    let mut nan = good;
    nan[2] = Point::new(f64::NAN, 30.0);
    let mut infinite = good;
    infinite[0] = Point::new(0.0, f64::INFINITY);
    assert_eq!(Flight::new(w(1), 0, nan, good, [0.0; 2], at(0)), None);
    assert_eq!(Flight::new(w(1), 0, good, infinite, [0.0; 2], at(0)), None);
    assert!(onto(window(), good).is_some());
    let bow_tie = [good[0], good[1], good[3], good[2]];
    assert!(onto(window(), bow_tie).is_none(), "its back");
    let line = [
        Point::new(0.0, 0.0),
        Point::new(10.0, 0.0),
        Point::new(20.0, 0.0),
        Point::new(30.0, 0.0),
    ];
    assert!(onto(window(), line).is_none(), "no area");
    let dart = [
        Point::new(0.0, 0.0),
        Point::new(100.0, 0.0),
        Point::new(20.0, 20.0),
        Point::new(0.0, 100.0),
    ];
    assert!(onto(window(), dart).is_none(), "not convex");
    let flipped = [good[1], good[0], good[3], good[2]];
    let flight = Flight::new(w(1), 0, good, flipped, [0.0; 2], at(0)).expect("a flight");
    assert!(
        (0..=600)
            .step_by(4)
            .any(|ms| flight.map_at(window(), &flipped, at(ms)).is_none()),
        "a flight through no area lands"
    );
}

/// m8-plan 3.3: at most four fly; a fifth lands the oldest at once; a window flies once.
#[test]
fn a_fifth_flight_lands_the_oldest() {
    assert_eq!(MAX_FLIGHTS, 4);
    let from = corners(rect(0.0, 0.0, 100.0, 75.0));
    let to = corners(rect(500.0, 0.0, 100.0, 75.0));
    let flight = |n: u32| Flight::new(w(n), 0, from, to, [0.0; 2], at(0)).expect("a flight");
    let mut flights = Flights::default();
    for n in 1..=4 {
        assert_eq!(flights.start(flight(n)), None, "{n}");
    }
    assert_eq!(flights.start(flight(5)), Some(w(1)), "the oldest lands");
    assert!(flights.of(w(1)).is_none());
    let order: Vec<WindowId> = flights.newest_first().map(Flight::window).collect();
    assert_eq!(order, [w(5), w(4), w(3), w(2)]);
    assert_eq!(flights.start(flight(3)), None, "a window flies once");
    let order: Vec<WindowId> = flights.newest_first().map(Flight::window).collect();
    assert_eq!(order, [w(3), w(5), w(4), w(2)]);
    assert!(flights.land(w(4)));
    assert!(!flights.land(w(4)));
    assert!(flights.moving(at(10)));
    flights.landed_by(at(3_000));
    assert!(!flights.moving(at(10)), "landed: none left");
    assert_eq!(flights.newest_first().count(), 0);
}

/// m8-plan 3.3: p's start velocity is the release's along the way (the pointer's velocity on
/// the line between the corners' centres over its length²), within the bound; none for a way
/// shorter than a pixel.
#[test]
fn the_release_s_velocity_starts_p_along_the_way() {
    let from = corners(rect(0.0, 0.0, 100.0, 75.0));
    let to = corners(rect(500.0, 0.0, 100.0, 75.0));
    let rate = |velocity: [f64; 2], to: Corners| {
        Flight::new(w(1), 0, from, to, velocity, at(0))
            .expect("a flight")
            .rate(at(0))
    };
    let about = |a: f64, b: f64| (a - b).abs() < 1e-9;
    assert!(about(rate([1_000.0, 0.0], to), 2.0), "toward");
    assert!(about(rate([-1_000.0, 0.0], to), -2.0), "away");
    assert!(about(rate([0.0, 3_000.0], to), 0.0), "across");
    assert!(about(rate([1e6, 0.0], to), MAX_START_RATE), "bounded");
    assert!(about(rate([-1e6, 0.0], to), -MAX_START_RATE), "bounded");
    let short = from.map(|p| Point::new(p.x() + 0.8, p.y()));
    assert!(
        about(rate([1_000.0, 0.0], short), 0.0),
        "no way to speak of"
    );
    assert!(about(rate([f64::NAN, 0.0], to), 0.0));
}
