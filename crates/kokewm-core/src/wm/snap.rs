// SPDX-License-Identifier: GPL-3.0-or-later
//! How the user's move of a window changes its size mode, as geometry (m2-plan 3.17; the
//! user's request of 2026-10-07; ADR-022 decision 11): dropped with the pointer in a snap
//! zone of an output (a band along an edge of its usable area, or a corner), a window is
//! maximized there or fills a part of the usable area ([`zone_at`]); kokeWM's own zone is the
//! top edge, where no other output lies above it, which maximizes. A maximized or snapped
//! window the pointer takes far enough goes back to its own size, held where the pointer
//! held it.

use koke_geom::{GlobalLogical, Point, Rect, Size};

/// In logical pixels: how far the pointer goes before a move snaps or unmaximizes a window,
/// and how far into an output's usable area the top edge snaps (Wayfire's move plugin).
pub(crate) const THRESHOLD: f64 = 10.0;

/// Whether the pointer went far enough from `from` to `to` for a move to change the size
/// mode of its window.
pub(crate) fn far_enough(from: Point<f64, GlobalLogical>, to: Point<f64, GlobalLogical>) -> bool {
    (to.x() - from.x()).hypot(to.y() - from.y()) >= THRESHOLD
}

/// An output as a snap sees it: where it is, and the part of it that windows may use.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct SnapArea<K> {
    pub(crate) output: K,
    pub(crate) frame: Rect<f64, GlobalLogical>,
    pub(crate) usable: Rect<f64, GlobalLogical>,
}

/// An edge, or a corner, of an output's usable area.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Edge {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Edge {
    fn is_corner(self) -> bool {
        matches!(
            self,
            Self::TopLeft | Self::TopRight | Self::BottomLeft | Self::BottomRight
        )
    }

    /// The edges a corner is on (an edge is on itself alone).
    fn sides(self) -> &'static [Self] {
        match self {
            Self::Top => &[Self::Top],
            Self::Bottom => &[Self::Bottom],
            Self::Left => &[Self::Left],
            Self::Right => &[Self::Right],
            Self::TopLeft => &[Self::Top, Self::Left],
            Self::TopRight => &[Self::Top, Self::Right],
            Self::BottomLeft => &[Self::Bottom, Self::Left],
            Self::BottomRight => &[Self::Bottom, Self::Right],
        }
    }
}

/// Where a window a zone takes goes.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum SnapTo {
    /// It is maximized on the output.
    Maximize,
    /// It fills this part of the output's usable area (each from 0 to 1).
    Part {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
}

/// A snap zone as the geometry sees it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Zone<K> {
    /// The policy's number of it.
    pub(crate) id: u32,
    /// The outputs it is on; `None`: every output.
    pub(crate) on: Option<Vec<K>>,
    pub(crate) edge: Edge,
    /// How far into the usable area from the edge, in logical pixels (the part of the output
    /// outside the usable area, a panel, counts too).
    pub(crate) depth: f64,
    /// At a corner: how far along each edge.
    pub(crate) corner: f64,
    /// It snaps where another output lies past the edge too.
    pub(crate) inner_edges: bool,
    pub(crate) to: SnapTo,
}

/// What a drop with the pointer at a place snaps to: the zone (its place in the zones), the
/// output, and the rectangle the window goes to there (its usable area for a maximize).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Snap<K> {
    pub(crate) zone: usize,
    pub(crate) area: SnapArea<K>,
    pub(crate) rect: Rect<f64, GlobalLogical>,
}

/// The zone of `zones` a window dropped with the pointer at `at` snaps to, among `outputs`:
/// on the output the pointer is on, a zone of that output whose band holds the pointer and
/// that may snap there (where another output lies past its edge, only one with
/// `inner_edges`). Corners come before edges; among them, the first in `zones`.
pub(crate) fn zone_at<K: Copy + PartialEq>(
    at: Point<f64, GlobalLogical>,
    outputs: &[SnapArea<K>],
    zones: &[Zone<K>],
) -> Option<Snap<K>> {
    let on = *outputs.iter().find(|o| o.frame.contains_point(at))?;
    let beyond = |edge: Edge| {
        let f = on.frame;
        let past = match edge {
            Edge::Top => Point::new(at.x(), f.top() - 1.0),
            Edge::Bottom => Point::new(at.x(), f.bottom() + 1.0),
            Edge::Left => Point::new(f.left() - 1.0, at.y()),
            _ => Point::new(f.right() + 1.0, at.y()),
        };
        outputs.iter().any(|o| o.frame.contains_point(past))
    };
    let u = on.usable;
    let in_band = |edge: Edge, depth: f64| match edge {
        Edge::Top => at.y() < u.top() + depth,
        Edge::Bottom => at.y() >= u.bottom() - depth,
        Edge::Left => at.x() < u.left() + depth,
        _ => at.x() >= u.right() - depth,
    };
    let along = |edge: Edge, corner: f64| match edge {
        Edge::Top | Edge::Bottom => {
            if matches!(edge, Edge::Top) {
                at.y() < u.top() + corner
            } else {
                at.y() >= u.bottom() - corner
            }
        }
        Edge::Left => at.x() < u.left() + corner,
        _ => at.x() >= u.right() - corner,
    };
    let takes = |zone: &Zone<K>| {
        if zone
            .on
            .as_ref()
            .is_some_and(|on_outputs| !on_outputs.contains(&on.output))
        {
            return false;
        }
        let sides = zone.edge.sides();
        sides.iter().enumerate().any(|(n, &side)| {
            let other = sides
                .get(1 - n.min(1))
                .copied()
                .filter(|_| sides.len() == 2);
            in_band(side, zone.depth)
                && other.is_none_or(|other| along(other, zone.corner))
                && (zone.inner_edges || !beyond(side))
        })
    };
    let first = |corners: bool| {
        zones
            .iter()
            .position(|zone| zone.edge.is_corner() == corners && takes(zone))
    };
    let zone = first(true).or_else(|| first(false))?;
    let rect = match zones[zone].to {
        SnapTo::Maximize => u,
        SnapTo::Part {
            x,
            y,
            width,
            height,
        } => Rect::new(
            Point::new(u.left() + x * u.width(), u.top() + y * u.height()),
            Size::new(width * u.width(), height * u.height()).ok()?,
        )
        .ok()?,
    };
    Some(Snap {
        zone,
        area: on,
        rect,
    })
}

/// M2's rule, kept as the reference kokeWM's own zone is checked against.
#[cfg(test)]
/// Where a window dropped with the pointer at `at` snaps among `outputs`: the output the
/// pointer is on, if the pointer is above that output's usable area (on a panel) or less
/// than [`THRESHOLD`] into it, and no other output lies above that output's top edge where
/// the pointer is (the pointer would go on into it).
pub(crate) fn top_edge<K: Copy>(
    at: Point<f64, GlobalLogical>,
    outputs: &[SnapArea<K>],
) -> Option<SnapArea<K>> {
    let on = outputs.iter().find(|o| o.frame.contains_point(at))?;
    if at.y() >= on.usable.top() + THRESHOLD {
        return None;
    }
    let above = Point::new(at.x(), on.frame.top() - 1.0);
    if outputs.iter().any(|o| o.frame.contains_point(above)) {
        return None;
    }
    Some(*on)
}

/// Where the pointer holds a window's frame: how far across it (a part of its width), and
/// how far down from its top (a length, and a part of its height).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Grip {
    across: f64,
    down: f64,
    down_part: f64,
}

impl Grip {
    /// How the pointer at `at` holds a frame at `frame` (a pointer outside it holds its
    /// nearest edge).
    pub(crate) fn new(frame: Rect<f64, GlobalLogical>, at: Point<f64, GlobalLogical>) -> Self {
        let part = |d: f64, len: f64| {
            if len > 0.0 {
                (d / len).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let down = (at.y() - frame.top()).clamp(0.0, frame.height());
        Self {
            across: part(at.x() - frame.left(), frame.width()),
            down,
            down_part: part(down, frame.height()),
        }
    }

    /// Where a frame of `size` goes for the pointer at `at` to hold it the same way: as far
    /// across its width, and as far down from its top, unless that is past its height (as far
    /// down its height then), so that the pointer stays on it.
    pub(crate) fn origin_for(
        &self,
        size: Size<f64, GlobalLogical>,
        at: Point<f64, GlobalLogical>,
    ) -> Point<f64, GlobalLogical> {
        let down = if self.down < size.h() {
            self.down
        } else {
            self.down_part * size.h()
        };
        Point::new(at.x() - self.across * size.w(), at.y() - down)
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{GlobalLogical, Point, Rect, Size};

    use super::{
        Edge, Grip, Snap, SnapArea, SnapTo, THRESHOLD, Zone, far_enough, top_edge, zone_at,
    };

    fn at(x: f64, y: f64) -> Point<f64, GlobalLogical> {
        Point::new(x, y)
    }

    fn size(w: f64, h: f64) -> Size<f64, GlobalLogical> {
        Size::new(w, h).expect("a valid size")
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(at(x, y), size(w, h)).expect("a valid rect")
    }

    fn output(key: u32, frame: Rect<f64, GlobalLogical>) -> SnapArea<u32> {
        SnapArea {
            output: key,
            frame,
            usable: frame,
        }
    }

    #[test]
    fn the_pointer_goes_far_enough_at_the_threshold() {
        assert!(!far_enough(at(100.0, 100.0), at(106.0, 107.9)));
        assert!(far_enough(at(100.0, 100.0), at(106.0, 108.0)), "6-8-10");
        assert!(far_enough(at(100.0, 100.0), at(100.0, 100.0 - THRESHOLD)));
    }

    #[test]
    fn the_top_edge_snaps_to_the_output_the_pointer_is_on() {
        let outputs = [
            output(1, rect(0.0, 0.0, 1280.0, 800.0)),
            output(2, rect(1280.0, 0.0, 1280.0, 800.0)),
        ];
        assert_eq!(top_edge(at(1600.0, 0.0), &outputs), Some(outputs[1]));
        assert_eq!(top_edge(at(10.0, 9.9), &outputs), Some(outputs[0]));
        assert_eq!(top_edge(at(10.0, 10.0), &outputs), None, "not near enough");
        assert_eq!(top_edge(at(10.0, 500.0), &outputs), None);
        assert_eq!(top_edge(at(-1.0, 0.0), &outputs), None, "on no output");
    }

    #[test]
    fn a_top_edge_with_an_output_above_does_not_snap() {
        // A small output above the left part of a big one.
        let outputs = [
            output(1, rect(0.0, 0.0, 640.0, 400.0)),
            output(2, rect(0.0, 400.0, 1920.0, 1080.0)),
        ];
        assert_eq!(top_edge(at(300.0, 402.0), &outputs), None, "under output 1");
        assert_eq!(top_edge(at(1000.0, 402.0), &outputs), Some(outputs[1]));
        assert_eq!(top_edge(at(300.0, 2.0), &outputs), Some(outputs[0]));
    }

    /// The user's desk: HDMI-A-2 and DP-4 at y = 360 on each side of DP-2 (scale 1.5, from
    /// y = 0). Nothing lies above any of them, so each top edge snaps, up to the shared
    /// borders; DP-2 snaps only at its own top.
    #[test]
    fn each_top_edge_of_the_users_desk_snaps_to_its_own_output() {
        let outputs = [
            output(1, rect(0.0, 360.0, 1920.0, 1080.0)),
            output(2, rect(1920.0, 0.0, 2560.0, 1440.0)),
            output(3, rect(4480.0, 360.0, 1920.0, 1080.0)),
        ];
        assert_eq!(top_edge(at(0.0, 360.0), &outputs), Some(outputs[0]));
        assert_eq!(top_edge(at(1919.5, 365.0), &outputs), Some(outputs[0]));
        assert_eq!(top_edge(at(1920.0, 5.0), &outputs), Some(outputs[1]));
        assert_eq!(top_edge(at(4479.5, 0.0), &outputs), Some(outputs[1]));
        assert_eq!(top_edge(at(4480.0, 369.9), &outputs), Some(outputs[2]));
        assert_eq!(top_edge(at(2000.0, 365.0), &outputs), None, "inside DP-2");
        assert_eq!(top_edge(at(100.0, 370.0), &outputs), None, "10 px down");
    }

    /// With a panel along the top, the pointer on the panel and just under it snaps.
    #[test]
    fn the_top_edge_is_that_of_the_usable_area() {
        let panel = SnapArea {
            output: 1,
            frame: rect(0.0, 0.0, 1280.0, 800.0),
            usable: rect(0.0, 30.0, 1280.0, 770.0),
        };
        assert_eq!(top_edge(at(500.0, 0.0), &[panel]), Some(panel));
        assert_eq!(top_edge(at(500.0, 39.0), &[panel]), Some(panel));
        assert_eq!(top_edge(at(500.0, 40.0), &[panel]), None);
    }

    #[test]
    fn a_grip_keeps_the_part_across_and_the_way_down() {
        let maximized = rect(0.0, 0.0, 1280.0, 800.0);
        let grip = Grip::new(maximized, at(640.0, 16.0));
        assert_eq!(
            grip.origin_for(size(72.0, 80.0), at(700.0, 60.0)),
            at(664.0, 44.0),
            "half across, 16 down"
        );
    }

    #[test]
    fn a_grip_past_the_new_height_keeps_the_part_down() {
        let maximized = rect(0.0, 0.0, 1280.0, 800.0);
        let grip = Grip::new(maximized, at(320.0, 400.0));
        assert_eq!(
            grip.origin_for(size(64.0, 48.0), at(320.0, 420.0)),
            at(304.0, 396.0),
            "a quarter across, half down"
        );
    }

    #[test]
    fn a_grip_outside_the_frame_holds_its_nearest_edge() {
        let frame = rect(100.0, 100.0, 200.0, 100.0);
        let grip = Grip::new(frame, at(50.0, 90.0));
        assert_eq!(
            grip.origin_for(size(50.0, 50.0), at(0.0, 0.0)),
            at(0.0, 0.0)
        );
        let grip = Grip::new(frame, at(400.0, 300.0));
        assert_eq!(
            grip.origin_for(size(50.0, 50.0), at(0.0, 0.0)),
            at(-50.0, -50.0)
        );
    }

    fn zone(id: u32, edge: Edge, to: SnapTo) -> Zone<u32> {
        Zone {
            id,
            on: None,
            edge,
            depth: 10.0,
            corner: 100.0,
            inner_edges: false,
            to,
        }
    }

    fn half(x: f64) -> SnapTo {
        SnapTo::Part {
            x,
            y: 0.0,
            width: 0.5,
            height: 1.0,
        }
    }

    fn quarter(x: f64, y: f64) -> SnapTo {
        SnapTo::Part {
            x,
            y,
            width: 0.5,
            height: 0.5,
        }
    }

    /// Wayfire's zones: the top maximizes, the sides take halves, the corners quarters.
    fn wayfire() -> Vec<Zone<u32>> {
        vec![
            zone(1, Edge::Top, SnapTo::Maximize),
            zone(2, Edge::Left, half(0.0)),
            zone(3, Edge::Right, half(0.5)),
            zone(4, Edge::TopLeft, quarter(0.0, 0.0)),
            zone(5, Edge::TopRight, quarter(0.5, 0.0)),
            zone(6, Edge::BottomLeft, quarter(0.0, 0.5)),
            zone(7, Edge::BottomRight, quarter(0.5, 0.5)),
            zone(8, Edge::Bottom, SnapTo::Maximize),
        ]
    }

    /// The id of the zone a drop at (`x`, `y`) snaps to, and where the window goes.
    fn snapped(
        at_: (f64, f64),
        outputs: &[SnapArea<u32>],
        zones: &[Zone<u32>],
    ) -> Option<(u32, Rect<f64, GlobalLogical>)> {
        zone_at(at(at_.0, at_.1), outputs, zones)
            .map(|Snap { zone, rect, .. }| (zones[zone].id, rect))
    }

    /// ADR-022 decision 11: the eight edges and corners, by their depth and their corner's
    /// length; the corners come before the edges they are on.
    #[test]
    fn each_edge_and_corner_snaps_within_its_band() {
        let one = [output(1, rect(0.0, 0.0, 1000.0, 800.0))];
        let zones = wayfire();
        let cases = [
            ((500.0, 0.0), Some((1, rect(0.0, 0.0, 1000.0, 800.0)))),
            ((500.0, 9.9), Some((1, rect(0.0, 0.0, 1000.0, 800.0)))),
            ((500.0, 10.0), None),
            ((0.0, 400.0), Some((2, rect(0.0, 0.0, 500.0, 800.0)))),
            ((999.0, 400.0), Some((3, rect(500.0, 0.0, 500.0, 800.0)))),
            ((990.0, 400.0), Some((3, rect(500.0, 0.0, 500.0, 800.0)))),
            ((989.9, 400.0), None),
            ((500.0, 799.0), Some((8, rect(0.0, 0.0, 1000.0, 800.0)))),
            ((50.0, 0.0), Some((4, rect(0.0, 0.0, 500.0, 400.0)))),
            ((0.0, 99.0), Some((4, rect(0.0, 0.0, 500.0, 400.0)))),
            ((0.0, 100.0), Some((2, rect(0.0, 0.0, 500.0, 800.0)))),
            ((100.0, 0.0), Some((1, rect(0.0, 0.0, 1000.0, 800.0)))),
            ((950.0, 5.0), Some((5, rect(500.0, 0.0, 500.0, 400.0)))),
            ((5.0, 750.0), Some((6, rect(0.0, 400.0, 500.0, 400.0)))),
            ((995.0, 795.0), Some((7, rect(500.0, 400.0, 500.0, 400.0)))),
            ((500.0, 400.0), None),
        ];
        for (point, expected) in cases {
            assert_eq!(snapped(point, &one, &zones), expected, "at {point:?}");
        }
        assert_eq!(
            snapped((500.0, 0.0), &one, &[]),
            None,
            "no zones: no snapping"
        );
    }

    /// m4-stage2-freeze 7.4 (J-155): an edge where another output lies past it snaps only
    /// with `inner_edges`; a zone of other outputs does not snap.
    #[test]
    fn an_inner_edge_snaps_only_where_the_zone_says() {
        let outputs = [
            output(1, rect(0.0, 0.0, 1000.0, 800.0)),
            output(2, rect(1000.0, 0.0, 1000.0, 800.0)),
        ];
        let right = zone(3, Edge::Right, half(0.5));
        assert_eq!(
            snapped((995.0, 400.0), &outputs, std::slice::from_ref(&right)),
            None
        );
        let inner = Zone {
            inner_edges: true,
            ..right.clone()
        };
        assert_eq!(
            snapped((995.0, 400.0), &outputs, std::slice::from_ref(&inner)),
            Some((3, rect(500.0, 0.0, 500.0, 800.0)))
        );
        assert_eq!(
            snapped((1995.0, 400.0), &outputs, std::slice::from_ref(&right)),
            Some((3, rect(1500.0, 0.0, 500.0, 800.0))),
            "the outer edge"
        );
        let elsewhere = Zone {
            on: Some(vec![2]),
            ..inner
        };
        assert_eq!(snapped((995.0, 400.0), &outputs, &[elsewhere]), None);
    }

    /// kokeWM's own zone (`koke_policy::declarations::builtin_snap_zones`) snaps as the M2
    /// rule ([`top_edge`]) on the user's desk.
    #[test]
    fn kokewms_own_zone_is_the_top_edge_rule() {
        let outputs = [
            output(1, rect(0.0, 360.0, 1920.0, 1080.0)),
            output(2, rect(1920.0, 0.0, 2560.0, 1440.0)),
            output(3, rect(4480.0, 360.0, 1920.0, 1080.0)),
        ];
        let own = [zone(0, Edge::Top, SnapTo::Maximize)];
        for (x, y) in [
            (0.0, 360.0),
            (1919.5, 365.0),
            (1920.0, 5.0),
            (4479.5, 0.0),
            (4480.0, 369.9),
            (2000.0, 365.0),
            (100.0, 370.0),
            (10.0, 10.0),
        ] {
            let by_zone = zone_at(at(x, y), &outputs, &own).map(|snap| snap.area);
            assert_eq!(by_zone, top_edge(at(x, y), &outputs), "at ({x}, {y})");
        }
    }
}
