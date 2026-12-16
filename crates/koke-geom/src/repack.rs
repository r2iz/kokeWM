// SPDX-License-Identifier: GPL-3.0-or-later
use std::cmp::Reverse;

use crate::rect::Rect;
use crate::size::Size;
use crate::space::GlobalLogical;

/// One output to re-pack: where it is, and the size it has from now on (after a change of
/// its scale, mode or transform).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputPlacement {
    /// The output's area now.
    pub before: Rect<i32, GlobalLogical>,
    /// Its logical size from now on.
    pub size: Size<i32, GlobalLogical>,
}

/// Why outputs could not be re-packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum RepackError {
    /// An output has an empty size.
    #[error("output {index} has an empty size")]
    EmptyOutput {
        /// Index of the offending output.
        index: usize,
    },
    /// The re-packed layout does not fit in `i32` coordinates.
    #[error("the re-packed layout does not fit in i32 coordinates")]
    Overflow,
}

/// Places outputs at their new sizes without gaps or overlaps, keeping how they sat
/// relative to each other, so that [`validate_layout`](crate::validate_layout) accepts the
/// result. Returns each output's area, in the order given.
///
/// The first output keeps its origin. Each other output is placed against one already placed:
/// the nearest one before the change (the longest shared edge, then the lower indices, among
/// equally near ones), on the same side of it as before. Along that side it keeps its offset
/// from whichever of the neighbour's start, end or centre it was closest to, so an output
/// aligned with an edge, or centred, stays so; it moves to share at least one unit of the
/// edge if it would not. An output that would overlap one placed earlier moves on, away from
/// its neighbour, until it touches the last one in its way.
///
/// A valid layout at its own sizes is returned as it is, so re-packing a re-packed layout
/// changes nothing.
pub fn repack(outputs: &[OutputPlacement]) -> Result<Vec<Rect<i32, GlobalLogical>>, RepackError> {
    if let Some(index) = outputs.iter().position(|output| output.size.is_empty()) {
        return Err(RepackError::EmptyOutput { index });
    }
    let before: Vec<Bounds> = outputs
        .iter()
        .map(|output| Bounds::of(&output.before))
        .collect();
    let mut placed: Vec<Option<Bounds>> = vec![None; outputs.len()];
    if let Some(first) = outputs.first() {
        placed[0] = Some(Bounds::at(before[0].x.start, before[0].y.start, first.size));
    }
    while let Some((parent, child)) = nearest_unplaced(&before, &placed) {
        let parent_now = placed[parent].expect("the parent is placed");
        let side = Side::of(&before[parent], &before[child]);
        let start = side.against(
            &before[parent],
            &parent_now,
            &before[child],
            outputs[child].size,
        );
        placed[child] = Some(side.slide_past(start, &placed));
    }
    placed
        .into_iter()
        .map(|bounds| bounds.expect("every output is placed").to_rect())
        .collect()
}

/// The placed and the unplaced output nearest each other before the change, if any output is
/// left to place.
fn nearest_unplaced(before: &[Bounds], placed: &[Option<Bounds>]) -> Option<(usize, usize)> {
    let is_placed = |i: usize| placed[i].is_some();
    (0..before.len())
        .filter(|&parent| is_placed(parent))
        .flat_map(|parent| {
            (0..before.len())
                .filter(move |&child| !is_placed(child))
                .map(move |child| (parent, child))
        })
        .min_by_key(|&(parent, child)| {
            let (a, b) = (&before[parent], &before[child]);
            (a.gap(b), Reverse(a.shared(b)), parent, child)
        })
}

/// An interval of one axis, in `i64` so that placing outputs cannot overflow before the
/// result is checked.
#[derive(Debug, Clone, Copy)]
struct Extent {
    start: i64,
    len: i64,
}

impl Extent {
    fn end(self) -> i64 {
        self.start + self.len
    }

    /// Twice the centre, to stay in integers.
    fn centre2(self) -> i64 {
        2 * self.start + self.len
    }

    /// How far apart the two are: positive for a gap, zero when they touch, negative when
    /// they overlap.
    fn gap(self, other: Self) -> i64 {
        (other.start - self.end()).max(self.start - other.end())
    }

    /// Where an interval of `len` goes along the edge shared with this one (which was
    /// `before`), given that it was at `child` then: at the same offset from the start, end
    /// or centre, whichever it was closest to, then moved to overlap this one by at least 1.
    fn align(self, before: Self, child: Self, len: i64) -> i64 {
        let starts = child.start - before.start;
        let ends = child.end() - before.end();
        let centres2 = child.centre2() - before.centre2();
        let candidates = [
            (2 * starts.abs(), self.start + starts),
            (2 * ends.abs(), self.end() + ends - len),
            (
                centres2.abs(),
                (self.centre2() + centres2 - len).div_euclid(2),
            ),
        ];
        let (_, start) = candidates
            .into_iter()
            .min_by_key(|&(distance, _)| distance)
            .expect("three candidates");
        start.clamp(self.start - len + 1, self.end() - 1)
    }
}

/// An output's area during re-packing.
#[derive(Debug, Clone, Copy)]
struct Bounds {
    x: Extent,
    y: Extent,
}

impl Bounds {
    fn of(rect: &Rect<i32, GlobalLogical>) -> Self {
        Self::at(i64::from(rect.left()), i64::from(rect.top()), rect.size())
    }

    fn at(left: i64, top: i64, size: Size<i32, GlobalLogical>) -> Self {
        Self {
            x: Extent {
                start: left,
                len: i64::from(size.w()),
            },
            y: Extent {
                start: top,
                len: i64::from(size.h()),
            },
        }
    }

    /// The larger of the horizontal and vertical gaps, or 0 for outputs that touch or overlap.
    fn gap(&self, other: &Self) -> i64 {
        self.x.gap(other.x).max(self.y.gap(other.y)).max(0)
    }

    /// How long an edge the two share (or, for outputs that overlap, how far they overlap):
    /// the larger overlap of the two axes.
    fn shared(&self, other: &Self) -> i64 {
        (-self.x.gap(other.x)).max(-self.y.gap(other.y))
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.x.gap(other.x) < 0 && self.y.gap(other.y) < 0
    }

    fn to_rect(self) -> Result<Rect<i32, GlobalLogical>, RepackError> {
        let edge = |v: i64| i32::try_from(v).map_err(|_| RepackError::Overflow);
        Rect::from_edges(
            edge(self.x.start)?,
            edge(self.y.start)?,
            edge(self.x.end())?,
            edge(self.y.end())?,
        )
        .map_err(|_| RepackError::Overflow)
    }
}

/// Which side of its neighbour an output is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Right,
    Left,
    Below,
    Above,
}

impl Side {
    /// The side of `parent` that `child` is on: along the axis in which their centres are
    /// further apart for their sizes (so outputs that share an edge are on that edge's side),
    /// horizontal and then right or below on ties.
    fn of(parent: &Bounds, child: &Bounds) -> Self {
        let dx2 = child.x.centre2() - parent.x.centre2();
        let dy2 = child.y.centre2() - parent.y.centre2();
        let across_x = i128::from(dx2.abs()) * i128::from(parent.y.len + child.y.len);
        let across_y = i128::from(dy2.abs()) * i128::from(parent.x.len + child.x.len);
        match (across_x >= across_y, dx2 >= 0, dy2 >= 0) {
            (true, true, _) => Self::Right,
            (true, false, _) => Self::Left,
            (false, _, true) => Self::Below,
            (false, _, false) => Self::Above,
        }
    }

    /// Whether the output moves towards larger coordinates away from its neighbour.
    fn forward(self) -> bool {
        matches!(self, Self::Right | Self::Below)
    }

    /// The axis across the side, then the axis along it.
    fn split(self, bounds: Bounds) -> (Extent, Extent) {
        match self {
            Self::Right | Self::Left => (bounds.x, bounds.y),
            Self::Below | Self::Above => (bounds.y, bounds.x),
        }
    }

    fn join(self, across: Extent, along: Extent) -> Bounds {
        match self {
            Self::Right | Self::Left => Bounds {
                x: across,
                y: along,
            },
            Self::Below | Self::Above => Bounds {
                x: along,
                y: across,
            },
        }
    }

    /// The child, at `size`, against this side of its parent (which was at `parent_before`
    /// and is at `parent_now`), placed along it as it was before.
    fn against(
        self,
        parent_before: &Bounds,
        parent_now: &Bounds,
        child_before: &Bounds,
        size: Size<i32, GlobalLogical>,
    ) -> Bounds {
        let (across_now, along_now) = self.split(*parent_now);
        let (_, along_before) = self.split(*parent_before);
        let (_, child_along) = self.split(*child_before);
        let (across_len, along_len) = self.split(Bounds::at(0, 0, size));
        let across_start = if self.forward() {
            across_now.end()
        } else {
            across_now.start - across_len.len
        };
        let along_start = along_now.align(along_before, child_along, along_len.len);
        self.join(
            Extent {
                start: across_start,
                len: across_len.len,
            },
            Extent {
                start: along_start,
                len: along_len.len,
            },
        )
    }

    /// `start` moved on, away from its neighbour, past every placed output in its way, to
    /// touch the farthest of the last ones it overlapped.
    fn slide_past(self, start: Bounds, placed: &[Option<Bounds>]) -> Bounds {
        let mut at = start;
        loop {
            let in_way = placed
                .iter()
                .flatten()
                .filter(|other| other.overlaps(&at))
                .map(|other| self.split(*other).0);
            let (across, along) = self.split(at);
            let next = if self.forward() {
                in_way.map(Extent::end).max()
            } else {
                in_way
                    .map(|other| other.start)
                    .min()
                    .map(|edge| edge - across.len)
            };
            let Some(start) = next else {
                return at;
            };
            at = self.join(
                Extent {
                    start,
                    len: across.len,
                },
                along,
            );
        }
    }
}
