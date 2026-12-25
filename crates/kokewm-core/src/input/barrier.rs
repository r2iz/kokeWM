// SPDX-License-Identifier: GPL-3.0-or-later
//! The barriers of an input capture (ADR-042): lines on the outer edges of the desktop that
//! the pointer would leave it over, by the rules of the InputCapture portal. Pure geometry,
//! in the desktop's logical pixels.

use koke_geom::{GlobalLogical, Point, Rect};

type Zone = Rect<i32, GlobalLogical>;

/// Why a line is no barrier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum BarrierError {
    #[error("it is neither horizontal nor vertical")]
    Slanted,
    #[error("it is not on the edge of one zone")]
    NoEdge,
    #[error("the desktop goes on behind it")]
    Inside,
}

/// The side of its zone a barrier is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// A barrier on the desktop's outer edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Barrier {
    side: Side,
    /// Where it is across its direction: its zone's edge.
    at: i32,
    /// The pixels along it, the last one not included.
    along: (i32, i32),
    zone: Zone,
}

impl Barrier {
    /// The barrier from (`x1`, `y1`) to (`x2`, `y2`), both pixels included, on the outer edge
    /// of the desktop that `zones` make: at a zone's left or top, or right after its last
    /// column or row, within that zone, and with no other zone behind it.
    ///
    /// # Errors
    /// The line is no such barrier.
    pub(crate) fn new(
        zones: &[Zone],
        (x1, y1, x2, y2): (i32, i32, i32, i32),
    ) -> Result<Self, BarrierError> {
        let vertical = x1 == x2;
        // A line of one pixel is either; a zone's edge says which.
        if !vertical && y1 != y2 {
            return Err(BarrierError::Slanted);
        }
        let mut found = Err(BarrierError::NoEdge);
        for zone in zones {
            let columns = (zone.left(), zone.right());
            let rows = (zone.top(), zone.bottom());
            for (side, at, line, along, within) in [
                (Side::Left, x1, columns.0, (y1, y2), rows),
                (Side::Right, x1, columns.1, (y1, y2), rows),
                (Side::Top, y1, rows.0, (x1, x2), columns),
                (Side::Bottom, y1, rows.1, (x1, x2), columns),
            ] {
                let straight = match side {
                    Side::Left | Side::Right => vertical,
                    Side::Top | Side::Bottom => y1 == y2,
                };
                let (from, to) = (along.0.min(along.1), along.0.max(along.1));
                if !straight || at != line || from < within.0 || to >= within.1 {
                    continue;
                }
                let barrier = Self {
                    side,
                    at,
                    along: (from, to + 1),
                    zone: *zone,
                };
                if !zones.iter().any(|zone| barrier.leads_into(zone)) {
                    return Ok(barrier);
                }
                found = Err(BarrierError::Inside);
            }
        }
        found
    }

    /// Whether `zone` has a pixel right behind the barrier.
    fn leads_into(&self, zone: &Zone) -> bool {
        let (columns, rows) = match self.side {
            Side::Left => ((self.at - 1, self.at), self.along),
            Side::Right => ((self.at, self.at + 1), self.along),
            Side::Top => (self.along, (self.at - 1, self.at)),
            Side::Bottom => (self.along, (self.at, self.at + 1)),
        };
        let overlap = |a: (i32, i32), b: (i32, i32)| a.0 < b.1 && b.0 < a.1;
        overlap(columns, (zone.left(), zone.right())) && overlap(rows, (zone.top(), zone.bottom()))
    }

    /// Whether a motion from `from` that was to go to `to`, and ended at `landed`, pushes over
    /// the barrier: it ends beside it, in its zone. One that slips past a corner onto another
    /// output ends there instead, and one along another zone's edge never was in this one.
    pub(crate) fn crossed(
        &self,
        from: Point<f64, GlobalLogical>,
        to: Point<f64, GlobalLogical>,
        landed: Point<f64, GlobalLogical>,
    ) -> bool {
        let at = f64::from(self.at);
        let (across, along) = match self.side {
            Side::Left | Side::Right => ((from.x(), to.x()), landed.y()),
            Side::Top | Side::Bottom => ((from.y(), to.y()), landed.x()),
        };
        let leaves = match self.side {
            Side::Left | Side::Top => across.0 >= at && across.1 < at,
            Side::Right | Side::Bottom => across.0 < at && across.1 >= at,
        };
        leaves
            && self.zone.to_f64().contains_point(landed)
            && (f64::from(self.along.0)..f64::from(self.along.1)).contains(&along)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::constraint::onto_desktop;

    fn zone(x: i32, y: i32, width: i32, height: i32) -> Zone {
        Rect::from_edges(x, y, x + width, y + height).unwrap()
    }

    /// The portal's own example: two screens of 1920x1080 side by side.
    #[test]
    fn the_outer_edges_of_two_screens_take_barriers() {
        let zones = [zone(0, 0, 1920, 1080), zone(1920, 0, 1920, 1080)];
        for line in [
            (0, 0, 1919, 0),
            (0, 1080, 1919, 1080),
            (1920, 0, 3839, 0),
            (1920, 1080, 3839, 1080),
            (0, 0, 0, 1079),
            (3840, 0, 3840, 1079),
            (3840, 900, 3840, 100),
        ] {
            assert!(Barrier::new(&zones, line).is_ok(), "{line:?}");
        }
        for (line, why) in [
            ((1920, 0, 1920, 1079), BarrierError::Inside),
            ((0, 0, 3839, 0), BarrierError::NoEdge),
            ((3839, 0, 3839, 1079), BarrierError::NoEdge),
            ((3840, 0, 3840, 1080), BarrierError::NoEdge),
            ((0, 0, 5, 5), BarrierError::Slanted),
        ] {
            assert_eq!(Barrier::new(&zones, line), Err(why), "{line:?}");
        }
        assert_eq!(Barrier::new(&[], (0, 0, 0, 9)), Err(BarrierError::NoEdge));
    }

    /// Where a smaller screen ends, the taller one's edge is an outer one.
    #[test]
    fn an_edge_is_outer_where_no_screen_is_behind_it() {
        let zones = [zone(-100, 0, 100, 200), zone(0, 0, 100, 100)];
        assert!(Barrier::new(&zones, (0, 100, 0, 199)).is_ok());
        assert_eq!(
            Barrier::new(&zones, (0, 99, 0, 199)),
            Err(BarrierError::Inside)
        );
        assert!(Barrier::new(&zones, (-100, 0, -100, 199)).is_ok());
    }

    /// Whether the pointer's way from `from` to `to` on the desktop of `zones` crosses
    /// `barrier`.
    fn crosses(zones: &[Zone], barrier: &Barrier, from: (f64, f64), to: (f64, f64)) -> bool {
        let desktop: Vec<_> = zones.iter().map(|zone| zone.to_f64()).collect();
        let (from, to) = (Point::new(from.0, from.1), Point::new(to.0, to.1));
        barrier.crossed(from, to, onto_desktop(to, &desktop).unwrap())
    }

    #[test]
    fn a_motion_off_the_desktop_over_the_line_crosses_it() {
        let zones = [zone(0, 0, 100, 100)];
        let barrier = |line| Barrier::new(&zones, line).unwrap();
        let crosses = |barrier: &Barrier, from, to| crosses(&zones, barrier, from, to);
        let right = barrier((100, 20, 100, 59));
        assert!(crosses(&right, (99.99, 30.0), (100.5, 30.0)));
        assert!(!crosses(&right, (99.0, 30.0), (99.9, 30.0)), "not yet");
        assert!(!crosses(&right, (99.99, 70.0), (120.0, 70.0)), "beside it");
        let left = barrier((0, 0, 0, 99));
        assert!(crosses(&left, (0.0, 50.0), (-0.5, 50.0)));
        assert!(!crosses(&left, (0.0, 50.0), (0.0, 60.0)), "along it");
        let top = barrier((0, 0, 99, 0));
        assert!(crosses(&top, (5.0, 0.0), (5.0, -3.0)));
        let bottom = barrier((0, 100, 99, 100));
        assert!(crosses(&bottom, (5.0, 99.0), (5.0, 100.0)));
        // A push into a corner is one over both of its edges.
        let whole = barrier((100, 0, 100, 99));
        for (from, to) in [
            ((99.99, 0.0), (110.0, -8.0)),
            ((99.99, 99.99), (110.0, 108.0)),
        ] {
            assert!(crosses(&whole, from, to));
            assert!(!crosses(&right, from, to), "beside it");
        }
    }

    /// Beside a taller screen: only the pointer that ends at the barrier crosses it.
    #[test]
    fn a_barrier_is_its_own_screens_alone() {
        let zones = [zone(0, 360, 1920, 1080), zone(1920, 0, 2560, 1440)];
        let crosses = |line, from, to| {
            let barrier = Barrier::new(&zones, line).unwrap();
            crosses(&zones, &barrier, from, to)
        };
        let bottom = (1920, 1440, 4479, 1440);
        assert!(crosses(bottom, (2000.0, 1439.99), (2000.0, 1445.0)));
        assert!(!crosses(bottom, (500.0, 1439.99), (500.0, 1445.0)));
        let left = (1920, 0, 1920, 359);
        assert!(crosses(left, (1925.0, 100.0), (1905.0, 100.0)));
        assert!(
            !crosses(left, (1925.0, 330.0), (1905.0, 350.0)),
            "onto the other"
        );
        assert!(
            !crosses(left, (1925.0, 350.0), (1913.0, 365.0)),
            "into the other"
        );
        // From the right side of the edge that the left screen has alone.
        let zones = [zone(0, 0, 100, 200), zone(100, 0, 100, 100)];
        let right = Barrier::new(&zones, (100, 100, 100, 199)).unwrap();
        let desktop: Vec<_> = zones.iter().map(|zone| zone.to_f64()).collect();
        let to = Point::new(102.0, 180.0);
        let landed = onto_desktop(to, &desktop).unwrap();
        assert!(!right.crossed(Point::new(102.0, 99.0), to, landed));
        assert!(right.crossed(Point::new(99.0, 180.0), to, landed));
    }
}
