// SPDX-License-Identifier: GPL-3.0-or-later
//! A client's `wl_region` as rectangles that do not overlap, so that a renderer blurs each
//! point once and never walks what the client wrote.

use std::sync::{Arc, OnceLock};

use smithay::utils::{Logical, Rectangle};
use smithay::wayland::compositor::{RectangleKind, RegionAttributes};

/// How many rectangles a client may add and subtract in one region.
const MAX_OPERATIONS: usize = 512;
/// How many disjoint rectangles a region may take, at any step.
const MAX_RECTS: usize = 512;

/// A region of more operations or rectangles than kokeWM follows.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a region of more than {MAX_OPERATIONS} operations or {MAX_RECTS} rectangles")]
pub(super) struct TooComplex;

type Rects = Arc<[Rectangle<i32, Logical>]>;

/// A client's region as it was when a request named it. Its rectangles are made as they are
/// first read, and once: a request costs its client a few bytes and they may cost a quarter of
/// a million steps, so only a region that a commit applied is worth them.
#[derive(Debug, Default)]
pub(super) struct CopiedRegion {
    region: RegionAttributes,
    rects: OnceLock<Result<Rects, TooComplex>>,
}

impl CopiedRegion {
    /// Refuses a region of too many operations; one of too many rectangles is found out by
    /// [`Self::rects`].
    pub(super) fn new(region: RegionAttributes) -> Result<Self, TooComplex> {
        if region.rects.len() > MAX_OPERATIONS {
            return Err(TooComplex);
        }
        Ok(Self {
            region,
            rects: OnceLock::new(),
        })
    }

    /// What stands for a region that [`Self::new`] refused.
    pub(super) fn refused() -> Self {
        Self {
            region: RegionAttributes::default(),
            rects: OnceLock::from(Err(TooComplex)),
        }
    }

    /// Whether the client added or subtracted anything.
    pub(super) fn has_operations(&self) -> bool {
        !self.region.rects.is_empty()
    }

    /// Its points as disjoint rectangles, none of them empty; what reaches past `i32` is cut
    /// there.
    pub(super) fn rects(&self) -> Result<Rects, TooComplex> {
        let rects = self.rects.get_or_init(|| {
            let rects = disjoint(&self.region);
            if let Err(error) = &rects {
                tracing::debug!(%error, "a client's blur region is refused: nothing is blurred");
            }
            rects
        });
        rects.clone()
    }

    #[cfg(test)]
    pub(super) fn is_computed(&self) -> bool {
        self.rects.get().is_some()
    }
}

/// `region`'s rectangles added and subtracted in order.
fn disjoint(region: &RegionAttributes) -> Result<Rects, TooComplex> {
    let mut held: Vec<Span> = Vec::new();
    for (kind, rect) in &region.rects {
        let span = Span::of(rect);
        let add = matches!(kind, RectangleKind::Add);
        if !span.has_area() || add && held.iter().any(|h| h.contains(span)) {
            continue;
        }
        // An added rectangle goes in whole and the ones before give way: cutting it by each of
        // them instead takes time cubic in what a client may send.
        held = held.iter().flat_map(|h| h.without(span)).collect();
        if add {
            held.push(span);
        }
        if held.len() > MAX_RECTS {
            return Err(TooComplex);
        }
    }
    Ok(held.into_iter().map(Span::rect).collect())
}

/// A rectangle by its edges, the far ones exclusive.
#[derive(Copy, Clone)]
struct Span {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Span {
    const EMPTY: Self = Self {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };

    fn of(rect: &Rectangle<i32, Logical>) -> Self {
        Self {
            left: rect.loc.x,
            top: rect.loc.y,
            right: rect.loc.x.saturating_add(rect.size.w),
            bottom: rect.loc.y.saturating_add(rect.size.h),
        }
    }

    fn rect(self) -> Rectangle<i32, Logical> {
        // No overflow: it is a part of one rectangle, whose size was an i32.
        Rectangle::new(
            (self.left, self.top).into(),
            (self.right - self.left, self.bottom - self.top).into(),
        )
    }

    fn has_area(&self) -> bool {
        self.left < self.right && self.top < self.bottom
    }

    fn contains(self, other: Self) -> bool {
        self.left <= other.left
            && self.top <= other.top
            && self.right >= other.right
            && self.bottom >= other.bottom
    }

    /// What `cut` leaves of it: up to four pieces.
    fn without(self, cut: Self) -> impl Iterator<Item = Self> {
        let common = Self {
            left: self.left.max(cut.left),
            top: self.top.max(cut.top),
            right: self.right.min(cut.right),
            bottom: self.bottom.min(cut.bottom),
        };
        let pieces = if common.has_area() {
            let above = Self {
                bottom: common.top,
                ..self
            };
            let beside = Self {
                left: self.left,
                right: self.right,
                ..common
            };
            let before = Self {
                right: common.left,
                ..beside
            };
            let after = Self {
                left: common.right,
                ..beside
            };
            let below = Self {
                top: common.bottom,
                ..self
            };
            [above, before, after, below]
        } else {
            [self, Self::EMPTY, Self::EMPTY, Self::EMPTY]
        };
        pieces.into_iter().filter(Self::has_area)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use smithay::utils::Point;

    use super::*;

    const ADD: RectangleKind = RectangleKind::Add;
    const SUBTRACT: RectangleKind = RectangleKind::Subtract;

    /// A rectangle's corner and size.
    type At = (i32, i32, i32, i32);

    fn rect((x, y, w, h): At) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    fn region(operations: &[(RectangleKind, At)]) -> RegionAttributes {
        RegionAttributes {
            rects: operations.iter().map(|&(k, r)| (k, rect(r))).collect(),
        }
    }

    /// The rectangles, or the refusal at either step.
    fn read(region: RegionAttributes) -> Result<Rects, TooComplex> {
        CopiedRegion::new(region)?.rects()
    }

    fn rects(operations: &[(RectangleKind, At)]) -> Vec<At> {
        read(region(operations))
            .expect("not too complex")
            .iter()
            .map(|r| (r.loc.x, r.loc.y, r.size.w, r.size.h))
            .collect()
    }

    #[test]
    fn the_rectangles_are_made_once_as_they_are_first_read() {
        let copied = CopiedRegion::new(region(&[(ADD, (0, 0, 10, 5))])).expect("not refused");
        assert!(!copied.is_computed());
        let first = copied.rects().expect("not too complex");
        let second = copied.rects().expect("not too complex");
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn a_refused_region_has_no_operations_and_stays_refused() {
        assert!(!CopiedRegion::refused().has_operations());
        assert_eq!(CopiedRegion::refused().rects(), Err(TooComplex));
        assert_eq!(CopiedRegion::default().rects(), Ok(Arc::default()));
    }

    #[test]
    fn rectangles_that_do_not_meet_stay_as_they_are() {
        assert!(rects(&[]).is_empty());
        assert_eq!(
            rects(&[(ADD, (0, 0, 10, 5)), (ADD, (10, 0, 5, 5))]),
            [(0, 0, 10, 5), (10, 0, 5, 5)]
        );
    }

    #[test]
    fn the_order_of_adding_and_subtracting_counts() {
        let (whole, hole) = ((0, 0, 30, 30), (10, 10, 10, 10));
        assert_eq!(rects(&[(SUBTRACT, hole), (ADD, whole)]), [whole]);
        assert_eq!(
            rects(&[(ADD, whole), (SUBTRACT, hole)]),
            [
                (0, 0, 30, 10),
                (0, 10, 10, 10),
                (20, 10, 10, 10),
                (0, 20, 30, 10)
            ]
        );
        assert!(rects(&[(ADD, whole), (SUBTRACT, whole)]).is_empty());
        assert_eq!(
            rects(&[(ADD, whole), (SUBTRACT, (-5, -5, 100, 100)), (ADD, hole)]),
            [hole]
        );
    }

    #[test]
    fn an_added_rectangle_already_covered_changes_nothing() {
        let whole = (0, 0, 30, 30);
        assert_eq!(
            rects(&[(ADD, whole), (ADD, (10, 10, 5, 5)), (ADD, whole)]),
            [whole]
        );
        assert_eq!(rects(&[(ADD, (10, 10, 5, 5)), (ADD, whole)]), [whole]);
    }

    #[test]
    fn empty_rectangles_are_dropped() {
        assert!(rects(&[(ADD, (3, 4, 0, 10)), (ADD, (3, 4, 10, 0))]).is_empty());
        assert_eq!(
            rects(&[(ADD, (0, 0, 9, 9)), (SUBTRACT, (4, 4, 0, 3))]),
            [(0, 0, 9, 9)]
        );
    }

    #[test]
    fn a_region_past_the_bounds_is_refused() {
        let row = |n: usize| -> Vec<_> { (0..n as i32).map(|i| (ADD, (i * 2, 0, 1, 1))).collect() };
        assert_eq!(rects(&row(512)).len(), 512);
        assert!(
            CopiedRegion::new(region(&row(513))).is_err(),
            "before any rectangle is made"
        );

        // Few operations, many rectangles: a hole makes three more.
        let holed = |holes: i32| {
            let mut operations = vec![(ADD, (0, 0, 10_000, 10_000))];
            operations.extend((0..holes).map(|i| (SUBTRACT, (i * 4 + 1, i * 4 + 1, 1, 1))));
            operations
        };
        assert_eq!(rects(&holed(170)).len(), 511);
        assert_eq!(read(region(&holed(171))), Err(TooComplex));
        let mut covered = holed(171);
        covered.push((ADD, (0, 0, 10_000, 10_000)));
        assert_eq!(
            read(region(&covered)),
            Err(TooComplex),
            "past the bound at a step, whatever comes after"
        );
    }

    #[test]
    fn the_far_edges_stop_at_the_largest_coordinate() {
        const MIN: i32 = i32::MIN;
        const MAX: i32 = i32::MAX;
        assert_eq!(
            rects(&[(ADD, (MAX - 10, MAX - 5, MAX, MAX))]),
            [(MAX - 10, MAX - 5, 10, 5)]
        );
        assert!(rects(&[(ADD, (MAX, 0, MAX, 10))]).is_empty());
        assert_eq!(rects(&[(ADD, (MIN, MIN, MAX, 1))]), [(MIN, MIN, MAX, 1)]);
        assert_eq!(
            rects(&[
                (ADD, (MIN, 0, MAX, 10)),
                (ADD, (-1, 0, MAX, 10)),
                (SUBTRACT, (MIN, 0, 10, MAX)),
            ]),
            [(MIN + 10, 0, MAX - 10, 10), (-1, 0, MAX, 10)]
        );
    }

    proptest! {
        /// Every point is in as many rectangles as the region says: one or none.
        #[test]
        fn the_rectangles_cover_the_regions_points_once(
            operations in proptest::collection::vec(
                (any::<bool>(), 0..12, 0..12, 0..8, 0..8),
                0..24,
            )
        ) {
            let operations: Vec<_> = operations
                .into_iter()
                .map(|(add, x, y, w, h)| (if add { ADD } else { SUBTRACT }, (x, y, w, h)))
                .collect();
            let region = region(&operations);
            let rects = read(region.clone()).expect("few rectangles");
            for point in (0..20).flat_map(|x| (0..20).map(move |y| Point::from((x, y)))) {
                let covering = rects.iter().filter(|r| r.contains(point)).count();
                prop_assert_eq!(covering, usize::from(region.contains(point)));
            }
            prop_assert!(rects.iter().all(|r| !r.is_empty()));
        }
    }
}
