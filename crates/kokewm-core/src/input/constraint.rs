// SPDX-License-Identifier: GPL-3.0-or-later
//! The pointer constraints' gate (m2-plan 4.2; zwp_pointer_constraints_v1 and
//! zwp_relative_pointer_v1): what one motion of the pointer does while the surface it is on
//! may constrain it. Pure: the app hands over that surface's constraint on the desktop's
//! coordinates, and carries out what the gate decides, in this order:
//! 1. activation: an inactive constraint activates once the pointer is where it holds, before
//!    the motion is handled, so that the first motion there is constrained already (m2-plan
//!    1.4);
//! 2. the relative motion, whatever happens to the position: a locked or clamped pointer
//!    still tells its client how the device moved;
//! 3. the position: a lock keeps the pointer where it is, a confinement clamps it into the
//!    area where it holds, and a device's motion never leaves the desktop.
//!
//! The area is the surface's, as it takes input (on each output, cut to the box that output's
//! clip draws it in, less the corners that clip cuts off: [`Area::clipped`]), and the regions
//! its client set there.

use koke_geom::{GlobalLogical, Point, Rect};

/// How close to the right and bottom edges of a half-open rectangle a clamped pointer goes:
/// wl_fixed's step, so that a client reads a point inside.
const EDGE: f64 = 1.0 / 256.0;

/// What a constraint does to the pointer while it is active.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ConstraintKind {
    /// The pointer stays where it is (`zwp_locked_pointer_v1`).
    Lock,
    /// The pointer stays in the area (`zwp_confined_pointer_v1`).
    Confine,
}

/// Whether a rectangle of a [`Region`] adds to it or takes away from it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum RegionOp {
    Add,
    Subtract,
}

/// A region as `wl_region` builds it, on the desktop: rectangles added and taken away in
/// order. A point is in it when the last of its rectangles that has the point adds.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Region(pub(crate) Vec<(RegionOp, Rect<f64, GlobalLogical>)>);

impl Region {
    fn contains(&self, p: Point<f64, GlobalLogical>) -> bool {
        self.last_with(p)
            .is_some_and(|(op, _)| *op == RegionOp::Add)
    }

    /// The last rectangle that has `p`.
    fn last_with(
        &self,
        p: Point<f64, GlobalLogical>,
    ) -> Option<&(RegionOp, Rect<f64, GlobalLogical>)> {
        self.0.iter().rev().find(|(_, rect)| rect.contains_point(p))
    }
}

/// Where a constraint holds: on its surface, as each output's clip leaves it input there
/// (`pieces`: the clip's box, less the corners it cuts off), and in each of `regions` (the
/// constraint's own region and the surface's input region, those that are set).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Area {
    pub(crate) surface: Rect<f64, GlobalLogical>,
    /// The outputs' pieces, in the order an output is found for a point; none where no clip
    /// cuts the surface.
    pieces: Vec<Piece>,
    pub(crate) regions: Vec<Region>,
}

/// The part of an area on one output: the surface in the box that output's clip draws it in
/// (`None`: the box leaves it none), less the corners `cut` off it there.
#[derive(Clone, Debug, PartialEq)]
struct Piece {
    output: Rect<f64, GlobalLogical>,
    surface: Option<Rect<f64, GlobalLogical>>,
    cut: Vec<CutCorner>,
}

/// A rounded corner a clip cuts off a surface: its square (its radius on a side), which
/// holds every point its arc cuts off, and the centre of its arc, the square's corner inside
/// the clip's box.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CutCorner {
    square: Rect<f64, GlobalLogical>,
    centre: Point<f64, GlobalLogical>,
}

impl CutCorner {
    /// The corner of `client` whose square is `square`.
    fn of(square: Rect<f64, GlobalLogical>, client: &Rect<f64, GlobalLogical>) -> Self {
        let x = if square.left() - client.left() <= client.right() - square.right() {
            square.right()
        } else {
            square.left()
        };
        let y = if square.top() - client.top() <= client.bottom() - square.bottom() {
            square.bottom()
        } else {
            square.top()
        };
        Self {
            square,
            centre: Point::new(x, y),
        }
    }

    /// Whether `to` is nearer the arc's centre than `from`.
    fn nearer(&self, to: Point<f64, GlobalLogical>, from: Point<f64, GlobalLogical>) -> bool {
        let distance =
            |p: Point<f64, GlobalLogical>| (p.x() - self.centre.x()).hypot(p.y() - self.centre.y());
        distance(to) < distance(from)
    }
}

/// Where a clip lets a surface tree take input, on the desktop: the box it draws the tree in,
/// less its `corners` (each a rounded corner's square, its radius on a side, which holds
/// every point the corner's arc cuts off).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TreeClip {
    pub(crate) client: Rect<f64, GlobalLogical>,
    pub(crate) corners: Vec<Rect<f64, GlobalLogical>>,
}

/// The clip of a surface tree on one output, on the desktop: the output's rectangle, and the
/// clip its frames draw the tree through there (`None`: they do not cut it).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OutputClip {
    pub(crate) output: Rect<f64, GlobalLogical>,
    pub(crate) clip: Option<TreeClip>,
}

impl Area {
    /// The area of `surface`, in each of `regions`, which no clip cuts.
    pub(crate) fn new(surface: Rect<f64, GlobalLogical>, regions: Vec<Region>) -> Self {
        Self {
            surface,
            pieces: Vec::new(),
            regions,
        }
    }

    /// The area of a surface of a tree the outputs' `clips` cut (in the order an output is
    /// found for a point, as the hit finds the clip there): on each output, on its clip's box
    /// only and in none of its corners; none where no clip's box has any of the surface.
    pub(crate) fn clipped(self, clips: Vec<OutputClip>) -> Option<Self> {
        let pieces: Vec<Piece> = clips
            .into_iter()
            .map(|OutputClip { output, clip }| match clip {
                Some(clip) => Piece {
                    output,
                    surface: self.surface.intersection(&clip.client),
                    cut: clip
                        .corners
                        .into_iter()
                        .map(|square| CutCorner::of(square, &clip.client))
                        .collect(),
                },
                None => Piece {
                    output,
                    surface: Some(self.surface),
                    cut: Vec::new(),
                },
            })
            .collect();
        pieces
            .iter()
            .any(|piece| piece.surface.is_some())
            .then_some(Self {
                surface: self.surface,
                pieces,
                regions: self.regions,
            })
    }

    fn contains(&self, p: Point<f64, GlobalLogical>) -> bool {
        self.on_surface(p) && !self.in_cut(p) && self.in_regions(p)
    }

    /// The piece of the output that has `p`; none off the outputs, or where no clip cuts.
    fn piece_at(&self, p: Point<f64, GlobalLogical>) -> Option<&Piece> {
        self.pieces
            .iter()
            .find(|piece| piece.output.contains_point(p))
    }

    /// The surface as the clip at `p` leaves it: in the clip's box (none if it leaves it
    /// none), or whole where no clip cuts.
    fn surface_at(&self, p: Point<f64, GlobalLogical>) -> Option<Rect<f64, GlobalLogical>> {
        match self.piece_at(p) {
            Some(piece) => piece.surface,
            None => Some(self.surface),
        }
    }

    /// Whether `p` is on the surface as the clip there leaves it.
    fn on_surface(&self, p: Point<f64, GlobalLogical>) -> bool {
        self.surface_at(p).is_some_and(|s| s.contains_point(p))
    }

    /// The corners the clip at `p` cuts off the surface.
    fn corners_at(&self, p: Point<f64, GlobalLogical>) -> &[CutCorner] {
        self.piece_at(p).map_or(&[], |piece| &piece.cut)
    }

    /// Whether `p` is in each of the regions.
    fn in_regions(&self, p: Point<f64, GlobalLogical>) -> bool {
        self.regions.iter().all(|r| r.contains(p))
    }

    /// Whether `p` is in a corner the clip there cuts off the surface.
    fn in_cut(&self, p: Point<f64, GlobalLogical>) -> bool {
        self.corners_at(p)
            .iter()
            .any(|corner| corner.square.contains_point(p))
    }

    /// Whether a pointer in a corner cut off the surface, at `at`, may go to `to`: on the
    /// surface, nearer the arc's centre of each cut corner that holds `at`, and in no other
    /// one (each point's corners those of the clip of its output), so that it never crosses
    /// an arc outward; and in the regions if `at` is (a hole
    /// of the input region there would give the pointer to what is under the surface). One
    /// outside the regions already goes inward all the same, so that it is not trapped.
    fn inward_of_cut(&self, at: Point<f64, GlobalLogical>, to: Point<f64, GlobalLogical>) -> bool {
        let holding = |p: Point<f64, GlobalLogical>| {
            self.corners_at(p)
                .iter()
                .filter(move |corner| corner.square.contains_point(p))
        };
        self.on_surface(to)
            && (!self.in_regions(at) || self.in_regions(to))
            && holding(at).all(|corner| corner.nearer(to, at))
            && holding(to).all(|corner| holding(at).any(|held| held == corner))
    }

    /// The rectangle around `at` that every part of the area which has `at` shares: a
    /// confined pointer is clamped into it. None if `at` is not in the area.
    fn cell_of(&self, at: Point<f64, GlobalLogical>) -> Option<Rect<f64, GlobalLogical>> {
        if !self.contains(at) {
            return None;
        }
        self.regions
            .iter()
            .try_fold(self.surface_at(at)?, |cell, region| {
                let (_, rect) = region.last_with(at)?;
                cell.intersection(rect)
            })
    }
}

/// The constraint of the surface the pointer is on, when it may hold there.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Constraint {
    pub(crate) kind: ConstraintKind,
    /// Its client was told it holds (`locked` or `confined`).
    pub(crate) active: bool,
    pub(crate) area: Area,
}

/// How a device moved, on the desktop's logical axes.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct RelativeMotion {
    /// After the device's acceleration.
    pub(crate) delta: Point<f64, GlobalLogical>,
    /// As the device moved.
    pub(crate) unaccel: Point<f64, GlobalLogical>,
}

/// One motion of the pointer, as the gate takes it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Motion {
    /// A relative device moved the pointer (libinput's mouse).
    By(RelativeMotion),
    /// The pointer is to be at this point (a tablet, the nested host's window).
    To(Point<f64, GlobalLogical>),
    /// A device moved without moving the pointer: its position comes with a motion of its
    /// own (the nested host's relative motion).
    Relative(RelativeMotion),
}

/// What the gate decided of one motion, in the order the app carries it out.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Gated {
    /// Activate the constraint, before anything else.
    pub(crate) activate: bool,
    /// The relative motion to send to the surface the pointer is on.
    pub(crate) relative: Option<RelativeMotion>,
    /// Where the pointer goes; `None`: it stays where it is, and no motion is sent.
    pub(crate) to: Option<Point<f64, GlobalLogical>>,
}

/// The gate of one motion: see the module documentation.
#[derive(Copy, Clone, Debug)]
pub(crate) struct ConstraintGate<'a> {
    /// The constraint of the surface the pointer is on, when it may hold there.
    pub(crate) constraint: Option<&'a Constraint>,
    /// The outputs: a device's motion stays on them.
    pub(crate) desktop: &'a [Rect<f64, GlobalLogical>],
}

impl ConstraintGate<'_> {
    /// What `motion` does with the pointer at `at`.
    pub(crate) fn pass(&self, at: Point<f64, GlobalLogical>, motion: Motion) -> Gated {
        let activate = self
            .constraint
            .is_some_and(|c| !c.active && c.area.contains(at));
        let holding = self
            .constraint
            .filter(|c| c.active || activate)
            .map(|c| (c.kind, &c.area));
        let (relative, wanted) = match motion {
            Motion::By(relative) => {
                let to = Point::new(at.x() + relative.delta.x(), at.y() + relative.delta.y());
                (Some(relative), onto_desktop(to, self.desktop))
            }
            Motion::To(to) => (None, Some(to)),
            Motion::Relative(relative) => (Some(relative), None),
        };
        let to = match holding {
            Some((ConstraintKind::Lock, _)) => None,
            Some((ConstraintKind::Confine, area)) => wanted.map(|to| confine(area, at, to)),
            None => wanted,
        };
        Gated {
            activate,
            relative,
            to,
        }
    }
}

/// Where a confined pointer at `at` goes when it would go to `to`: there if that is in
/// `area`; else `to` clamped into the part of the area around `at`, or failing that the
/// part of the motion along one axis that stays in the area, or nowhere. A pointer that is
/// not in the area (it changed under it) goes to `to`, so that it is never trapped; but one
/// in a corner cut off its surface since (a rounded corner that grew under it) goes only
/// into the area or inward ([`Area::inward_of_cut`]: a slow motion toward the window), else
/// stays: never on through the cut corner, whose leave would end the confinement
/// (W7C-R3-7, W8 review m1).
fn confine(
    area: &Area,
    at: Point<f64, GlobalLogical>,
    to: Point<f64, GlobalLogical>,
) -> Point<f64, GlobalLogical> {
    if area.contains(to) {
        return to;
    }
    let Some(cell) = area.cell_of(at) else {
        let cut_under_it = area.on_surface(at) && area.in_cut(at);
        return if !cut_under_it || area.inward_of_cut(at, to) {
            to
        } else {
            at
        };
    };
    [
        clamp(to, &cell),
        Point::new(to.x(), at.y()),
        Point::new(at.x(), to.y()),
    ]
    .into_iter()
    .find(|&p| area.contains(p))
    .unwrap_or(at)
}

/// The point of the desktop closest to `to`; none without outputs.
pub(crate) fn onto_desktop(
    to: Point<f64, GlobalLogical>,
    desktop: &[Rect<f64, GlobalLogical>],
) -> Option<Point<f64, GlobalLogical>> {
    if desktop.iter().any(|output| output.contains_point(to)) {
        return Some(to);
    }
    let distance = |p: &Point<f64, GlobalLogical>| (p.x() - to.x()).hypot(p.y() - to.y());
    desktop
        .iter()
        .map(|output| clamp(to, output))
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
}

/// `p` moved into the half-open `rect` (just short of its right and bottom edges).
pub(crate) fn clamp(
    p: Point<f64, GlobalLogical>,
    rect: &Rect<f64, GlobalLogical>,
) -> Point<f64, GlobalLogical> {
    let axis = |v: f64, low: f64, high: f64| v.min(high - EDGE).max(low);
    Point::new(
        axis(p.x(), rect.left(), rect.right()),
        axis(p.y(), rect.top(), rect.bottom()),
    )
}

#[cfg(test)]
mod tests {
    use koke_geom::{GlobalLogical, Point, Rect};

    use super::{
        Area, Constraint, ConstraintGate, ConstraintKind, Gated, Motion, OutputClip, Region,
        RegionOp, RelativeMotion, TreeClip,
    };

    type P = Point<f64, GlobalLogical>;

    fn p(x: f64, y: f64) -> P {
        Point::new(x, y)
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::from_edges(x, y, x + w, y + h).expect("a rectangle")
    }

    /// One 1920x1080 output at the origin.
    fn desktop() -> Vec<Rect<f64, GlobalLogical>> {
        vec![rect(0.0, 0.0, 1920.0, 1080.0)]
    }

    /// A 200x150 surface at (100, 100), with `regions`.
    fn area(regions: Vec<Region>) -> Area {
        Area::new(rect(100.0, 100.0, 200.0, 150.0), regions)
    }

    /// `clip` on the one output of [`desktop`].
    fn one_output(clip: TreeClip) -> Vec<OutputClip> {
        vec![OutputClip {
            output: desktop()[0],
            clip: Some(clip),
        }]
    }

    fn constraint(kind: ConstraintKind, active: bool, regions: Vec<Region>) -> Constraint {
        Constraint {
            kind,
            active,
            area: area(regions),
        }
    }

    fn rel(dx: f64, dy: f64) -> RelativeMotion {
        RelativeMotion {
            delta: p(dx, dy),
            unaccel: p(dx / 2.0, dy / 2.0),
        }
    }

    fn pass(constraint: Option<&Constraint>, at: P, motion: Motion) -> Gated {
        let desktop = desktop();
        ConstraintGate {
            constraint,
            desktop: &desktop,
        }
        .pass(at, motion)
    }

    #[test]
    fn without_a_constraint_a_device_moves_the_pointer_and_its_client_hears_how() {
        let gated = pass(None, p(10.0, 10.0), Motion::By(rel(5.0, -3.0)));
        assert_eq!(
            gated,
            Gated {
                activate: false,
                relative: Some(rel(5.0, -3.0)),
                to: Some(p(15.0, 7.0)),
            }
        );
        assert_eq!(
            pass(None, p(10.0, 10.0), Motion::To(p(400.0, 300.0))),
            Gated {
                activate: false,
                relative: None,
                to: Some(p(400.0, 300.0)),
            },
            "an absolute motion has no relative one"
        );
        assert_eq!(
            pass(None, p(10.0, 10.0), Motion::Relative(rel(5.0, -3.0))),
            Gated {
                activate: false,
                relative: Some(rel(5.0, -3.0)),
                to: None,
            },
            "a relative motion alone leaves the position to its absolute one"
        );
    }

    #[test]
    fn a_devices_motion_stays_on_the_desktop() {
        let at = p(1915.0, 5.0);
        let gated = pass(None, at, Motion::By(rel(20.0, -20.0)));
        assert_eq!(gated.to, Some(p(1920.0 - super::EDGE, 0.0)));
        assert_eq!(
            gated.relative,
            Some(rel(20.0, -20.0)),
            "the device did move"
        );

        // Two outputs side by side, the second lower: the closest point of either.
        let desktop = [
            rect(0.0, 0.0, 1920.0, 1080.0),
            rect(1920.0, 360.0, 1920.0, 1080.0),
        ];
        let gate = ConstraintGate {
            constraint: None,
            desktop: &desktop,
        };
        assert_eq!(
            gate.pass(p(1900.0, 100.0), Motion::By(rel(40.0, 0.0))).to,
            Some(p(1920.0 - super::EDGE, 100.0)),
            "above the second output, the first one's edge is the closest"
        );
        assert_eq!(
            gate.pass(p(1900.0, 500.0), Motion::By(rel(40.0, 0.0))).to,
            Some(p(1940.0, 500.0))
        );
        let none = ConstraintGate {
            constraint: None,
            desktop: &[],
        };
        assert_eq!(
            none.pass(p(1.0, 1.0), Motion::By(rel(4.0, 4.0))).to,
            None,
            "without outputs the pointer goes nowhere"
        );
    }

    #[test]
    fn a_lock_activates_on_the_first_motion_where_it_holds_and_keeps_the_pointer_there() {
        let lock = constraint(ConstraintKind::Lock, false, Vec::new());
        let at = p(150.0, 150.0);
        assert_eq!(
            pass(Some(&lock), at, Motion::By(rel(5.0, 5.0))),
            Gated {
                activate: true,
                relative: Some(rel(5.0, 5.0)),
                to: None,
            },
            "the motion that activates it is locked already"
        );
        let active = constraint(ConstraintKind::Lock, true, Vec::new());
        assert_eq!(
            pass(Some(&active), at, Motion::By(rel(-50.0, 900.0))),
            Gated {
                activate: false,
                relative: Some(rel(-50.0, 900.0)),
                to: None,
            }
        );
        assert_eq!(
            pass(Some(&active), at, Motion::To(p(1000.0, 1000.0))),
            Gated {
                activate: false,
                relative: None,
                to: None,
            },
            "an absolute motion does not move a locked pointer either"
        );
        assert_eq!(
            pass(Some(&active), at, Motion::Relative(rel(3.0, 3.0))).relative,
            Some(rel(3.0, 3.0))
        );
    }

    #[test]
    fn a_constraint_activates_only_inside_its_region() {
        // The lock holds on the left half of the surface only.
        let left = Region(vec![(RegionOp::Add, rect(100.0, 100.0, 100.0, 150.0))]);
        let lock = constraint(ConstraintKind::Lock, false, vec![left]);
        let outside = pass(Some(&lock), p(250.0, 150.0), Motion::By(rel(-10.0, 0.0)));
        assert_eq!(
            outside,
            Gated {
                activate: false,
                relative: Some(rel(-10.0, 0.0)),
                to: Some(p(240.0, 150.0)),
            }
        );
        let inside = pass(Some(&lock), p(150.0, 150.0), Motion::By(rel(-10.0, 0.0)));
        assert!(inside.activate);
        assert_eq!(inside.to, None);

        // The surface's input region counts too: a hole in it is not where the lock holds.
        let hole = Region(vec![
            (RegionOp::Add, rect(100.0, 100.0, 200.0, 150.0)),
            (RegionOp::Subtract, rect(140.0, 140.0, 20.0, 20.0)),
        ]);
        let lock = constraint(ConstraintKind::Lock, false, vec![hole]);
        assert!(!pass(Some(&lock), p(150.0, 150.0), Motion::By(rel(1.0, 0.0))).activate);
        assert!(pass(Some(&lock), p(120.0, 150.0), Motion::By(rel(1.0, 0.0))).activate);
    }

    #[test]
    fn a_confinement_clamps_the_pointer_to_its_surface_and_the_client_hears_the_whole_motion() {
        let confine = constraint(ConstraintKind::Confine, true, Vec::new());
        let at = p(290.0, 200.0);
        assert_eq!(
            pass(Some(&confine), at, Motion::By(rel(5.0, 5.0))).to,
            Some(p(295.0, 205.0)),
            "inside, the pointer moves"
        );
        let clamped = pass(Some(&confine), at, Motion::By(rel(50.0, 100.0)));
        assert_eq!(
            clamped,
            Gated {
                activate: false,
                relative: Some(rel(50.0, 100.0)),
                to: Some(p(300.0 - super::EDGE, 250.0 - super::EDGE)),
            }
        );
        assert_eq!(
            pass(Some(&confine), at, Motion::To(p(0.0, 0.0))).to,
            Some(p(100.0, 100.0)),
            "an absolute motion is clamped too"
        );
        let inactive = constraint(ConstraintKind::Confine, false, Vec::new());
        let first = pass(Some(&inactive), at, Motion::By(rel(50.0, 0.0)));
        assert!(first.activate);
        assert_eq!(
            first.to,
            Some(p(300.0 - super::EDGE, 200.0)),
            "clamped from the first motion"
        );
    }

    #[test]
    fn a_confinement_to_a_region_keeps_the_pointer_in_its_rectangle() {
        let region = Region(vec![(RegionOp::Add, rect(150.0, 150.0, 50.0, 50.0))]);
        let confine = constraint(ConstraintKind::Confine, true, vec![region]);
        let at = p(160.0, 160.0);
        assert_eq!(
            pass(Some(&confine), at, Motion::By(rel(-100.0, 20.0))).to,
            Some(p(150.0, 180.0))
        );
        assert_eq!(
            pass(Some(&confine), at, Motion::By(rel(10.0, 10.0))).to,
            Some(p(170.0, 170.0))
        );
    }

    #[test]
    fn a_confinement_slides_along_a_hole_and_stops_where_it_cannot() {
        // An L: the square (150, 150)-(200, 200) without its top-right quarter.
        let region = Region(vec![
            (RegionOp::Add, rect(150.0, 150.0, 50.0, 50.0)),
            (RegionOp::Subtract, rect(175.0, 150.0, 25.0, 25.0)),
        ]);
        let confine = constraint(ConstraintKind::Confine, true, vec![region]);
        // From the bottom-left part up and right into the hole: up only.
        assert_eq!(
            pass(Some(&confine), p(180.0, 190.0), Motion::By(rel(0.0, -30.0))).to,
            Some(p(180.0, 190.0)),
            "straight into the hole: stays"
        );
        assert_eq!(
            pass(Some(&confine), p(170.0, 160.0), Motion::By(rel(10.0, -5.0))).to,
            Some(p(170.0, 155.0)),
            "the horizontal part would end in the hole: the vertical part goes"
        );
        assert_eq!(
            pass(
                Some(&confine),
                p(190.0, 190.0),
                Motion::By(rel(-5.0, -30.0))
            )
            .to,
            Some(p(185.0, 190.0)),
            "the vertical part would end in the hole: the horizontal part goes"
        );
    }

    #[test]
    fn a_confined_pointer_outside_its_area_moves_freely() {
        // The region changed under the pointer: the pointer is not trapped.
        let region = Region(vec![(RegionOp::Add, rect(250.0, 100.0, 50.0, 50.0))]);
        let confine = constraint(ConstraintKind::Confine, true, vec![region]);
        assert_eq!(
            pass(Some(&confine), p(120.0, 200.0), Motion::By(rel(-40.0, 0.0))).to,
            Some(p(80.0, 200.0))
        );
    }

    /// W7C-R3-7: a pointer confined while its window's corners were square, in what is now a
    /// rounded corner's square (the radius grew under it): a motion out through the corner
    /// leaves it where it is, a motion into the area goes there.
    #[test]
    fn a_confined_pointer_in_a_corner_cut_under_it_goes_only_into_its_area() {
        let corner = rect(100.0, 234.0, 16.0, 16.0);
        let clipped = area(Vec::new())
            .clipped(one_output(TreeClip {
                client: rect(100.0, 100.0, 200.0, 150.0),
                corners: vec![corner],
            }))
            .expect("the surface is in the clip's box");
        let confine = Constraint {
            kind: ConstraintKind::Confine,
            active: true,
            area: clipped,
        };
        let at = p(110.0, 240.0);
        assert_eq!(
            pass(Some(&confine), at, Motion::By(rel(-15.0, 15.0))).to,
            Some(at),
            "off the surface through the corner: stays"
        );
        assert_eq!(
            pass(Some(&confine), at, Motion::By(rel(-5.0, 5.0))).to,
            Some(at),
            "further into the corner: stays"
        );
        assert_eq!(
            pass(Some(&confine), at, Motion::By(rel(10.0, 0.0))).to,
            Some(p(120.0, 240.0)),
            "into the area: goes"
        );
        assert_eq!(
            pass(Some(&confine), at, Motion::To(p(150.0, 150.0))).to,
            Some(p(150.0, 150.0))
        );
    }

    /// W8 review m1: a pointer in a corner cut under it follows a slow motion toward the
    /// arc's centre (the square's corner inside the box, here (116, 234)), which never
    /// crosses the arc outward; a motion away from the centre leaves it where it is.
    #[test]
    fn a_confined_pointer_in_a_corner_cut_under_it_follows_slow_motions_inward() {
        let clipped = area(Vec::new())
            .clipped(one_output(TreeClip {
                client: rect(100.0, 100.0, 200.0, 150.0),
                corners: vec![rect(100.0, 234.0, 16.0, 16.0)],
            }))
            .expect("the surface is in the clip's box");
        let confine = Constraint {
            kind: ConstraintKind::Confine,
            active: true,
            area: clipped,
        };
        let at = p(110.0, 240.0);
        let to = |dx, dy| pass(Some(&confine), at, Motion::By(rel(dx, dy))).to;
        assert_eq!(
            to(3.0, 0.0),
            Some(p(113.0, 240.0)),
            "3 px toward the centre"
        );
        assert_eq!(to(1.0, -1.0), Some(p(111.0, 239.0)), "1 px up and right");
        assert_eq!(to(0.0, 3.0), Some(at), "3 px down, away from it: stays");
        assert_eq!(to(-3.0, 0.0), Some(at), "3 px left, away from it: stays");
    }

    /// W8-R2#4: a pointer in a corner cut under it that is in the regions (here the surface's
    /// input region less a hole of one pixel) goes inward only where they are too: a slow
    /// motion into the hole leaves it where it is (there the hit leaves the surface, whose
    /// leave would end the confinement). One outside the regions already (the client moved
    /// them under it) still goes inward, as before, so that it is not trapped.
    #[test]
    fn a_confined_pointer_does_not_step_into_a_region_hole() {
        let confined = |hole: Rect<f64, GlobalLogical>| Constraint {
            kind: ConstraintKind::Confine,
            active: true,
            area: area(vec![Region(vec![
                (RegionOp::Add, rect(100.0, 100.0, 200.0, 150.0)),
                (RegionOp::Subtract, hole),
            ])])
            .clipped(one_output(TreeClip {
                client: rect(100.0, 100.0, 200.0, 150.0),
                corners: vec![rect(100.0, 234.0, 16.0, 16.0)],
            }))
            .expect("the surface is in the clip's box"),
        };
        let at = p(110.0, 240.0);
        let to = |confine: &Constraint, dx, dy| pass(Some(confine), at, Motion::By(rel(dx, dy))).to;
        let hole = confined(rect(113.0, 240.0, 1.0, 1.0));
        assert_eq!(
            to(&hole, 3.0, 0.0),
            Some(at),
            "3 px toward the centre, into the hole: stays"
        );
        assert_eq!(
            to(&hole, 1.0, -1.0),
            Some(p(111.0, 239.0)),
            "1 px up and right, beside the hole: goes"
        );
        let outside = confined(rect(108.0, 238.0, 4.0, 4.0));
        assert_eq!(
            to(&outside, 3.0, 0.0),
            Some(p(113.0, 240.0)),
            "outside the regions already: goes inward as before"
        );
    }

    /// A clip's box narrows the surface; its corners are cut off it, and a confinement there
    /// slides along them.
    #[test]
    fn a_clipped_surfaces_area_is_its_box_less_its_corners() {
        let corner = rect(250.0, 100.0, 10.0, 10.0);
        let clipped = area(Vec::new())
            .clipped(one_output(TreeClip {
                client: rect(160.0, 100.0, 100.0, 150.0),
                corners: vec![corner],
            }))
            .expect("overlapping");
        assert_eq!(
            clipped.pieces[0].surface,
            Some(rect(160.0, 100.0, 100.0, 150.0))
        );
        let confine = Constraint {
            kind: ConstraintKind::Confine,
            active: true,
            area: clipped,
        };
        assert_eq!(
            pass(Some(&confine), p(200.0, 200.0), Motion::By(rel(-80.0, 0.0))).to,
            Some(p(160.0, 200.0)),
            "clamped into the box"
        );
        assert_eq!(
            pass(Some(&confine), p(255.0, 120.0), Motion::By(rel(0.0, -15.0))).to,
            Some(p(255.0, 120.0)),
            "straight into the corner: stays"
        );
        assert!(
            area(Vec::new())
                .clipped(one_output(TreeClip {
                    client: rect(400.0, 100.0, 10.0, 10.0),
                    corners: Vec::new(),
                }))
                .is_none(),
            "a surface outside the box has no area"
        );
    }

    /// W8-R2#1: a surface across two outputs, cut only by the right one's clip (its lower
    /// right corner): a point is cut by the corners of the output it is on. A confined pointer
    /// on the left one that moves into that corner stays out of it, on the surface; the same
    /// square on the left one is not cut.
    #[test]
    fn each_point_of_an_area_is_cut_by_the_clip_of_its_output() {
        let surface = rect(100.0, 100.0, 200.0, 150.0);
        let corner = rect(284.0, 234.0, 16.0, 16.0);
        let clips = vec![
            OutputClip {
                output: rect(0.0, 0.0, 200.0, 1080.0),
                clip: None,
            },
            OutputClip {
                output: rect(200.0, 0.0, 1720.0, 1080.0),
                clip: Some(TreeClip {
                    client: surface,
                    corners: vec![rect(100.0, 234.0, 16.0, 16.0), corner],
                }),
            },
        ];
        let confine = Constraint {
            kind: ConstraintKind::Confine,
            active: true,
            area: area(Vec::new()).clipped(clips).expect("on the surface"),
        };
        let to = |at, dx, dy| pass(Some(&confine), at, Motion::By(rel(dx, dy))).to;
        assert_eq!(
            to(p(140.0, 200.0), 158.0, 48.0),
            Some(p(298.0, 200.0)),
            "into the right output's corner: along its side instead"
        );
        assert_eq!(
            to(p(140.0, 200.0), -30.0, 48.0),
            Some(p(110.0, 248.0)),
            "the left output's same corner is not cut"
        );
        assert_eq!(
            to(p(140.0, 200.0), 100.0, 0.0),
            Some(p(240.0, 200.0)),
            "across the outputs"
        );
    }

    #[test]
    fn an_inactive_constraint_does_not_hold_outside_its_area() {
        let confine = constraint(ConstraintKind::Confine, false, Vec::new());
        assert_eq!(
            pass(Some(&confine), p(50.0, 50.0), Motion::By(rel(10.0, 10.0))),
            Gated {
                activate: false,
                relative: Some(rel(10.0, 10.0)),
                to: Some(p(60.0, 60.0)),
            }
        );
    }
}
