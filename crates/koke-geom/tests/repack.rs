// SPDX-License-Identifier: GPL-3.0-or-later
use koke_geom::{
    GlobalLogical, OutputPlacement, Point, Rect, RepackError, Size, repack, validate_layout,
};
use proptest::prelude::*;

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect<i32, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).unwrap()).unwrap()
}

fn size(w: i32, h: i32) -> Size<i32, GlobalLogical> {
    Size::new(w, h).unwrap()
}

/// `before` resized to `w` × `h`.
fn resized(before: Rect<i32, GlobalLogical>, w: i32, h: i32) -> OutputPlacement {
    OutputPlacement {
        before,
        size: size(w, h),
    }
}

/// `before` at its own size.
fn kept(before: Rect<i32, GlobalLogical>) -> OutputPlacement {
    OutputPlacement {
        before,
        size: before.size(),
    }
}

/// This machine's outputs (m2-plan 1.3): HDMI-A-2 at 1.0, DP-2 (3840 × 2160) at 1.5 and
/// DP-4 at 1.0, bottoms aligned.
const HDMI: (i32, i32, i32, i32) = (0, 360, 1920, 1080);
const DP2: (i32, i32, i32, i32) = (1920, 0, 2560, 1440);
const DP4: (i32, i32, i32, i32) = (4480, 360, 1920, 1080);

fn desk() -> [Rect<i32, GlobalLogical>; 3] {
    [HDMI, DP2, DP4].map(|(x, y, w, h)| rect(x, y, w, h))
}

#[test]
fn no_outputs_repack_to_none() {
    assert_eq!(repack(&[]), Ok(vec![]));
}

#[test]
fn a_valid_layout_at_the_same_sizes_stays_as_it_is() {
    let placements = desk().map(kept);
    assert_eq!(repack(&placements), Ok(desk().to_vec()));
}

/// Outputs that meet only at a corner do not hang on each other: each hangs on one it shares
/// an edge with.
#[test]
fn a_grid_whose_outputs_meet_at_corners_stays_as_it_is() {
    let grid = [
        rect(0, 0, 1000, 1000),
        rect(1000, 0, 1000, 1000),
        rect(0, 1000, 1000, 1000),
        rect(1000, 1000, 1000, 1000),
    ];
    let reversed = [grid[0], grid[3], grid[2], grid[1]];

    for layout in [grid, reversed] {
        assert_eq!(repack(&layout.map(kept)), Ok(layout.to_vec()));
    }
}

/// DP-2 from 1.5 to 1.0 (3840 × 2160 logical): DP-4 moves right to its new edge, and both
/// small outputs stay aligned with DP-2's bottom as they were.
#[test]
fn a_larger_middle_output_pushes_its_right_neighbour_and_keeps_the_bottoms_aligned() {
    let [hdmi, dp2, dp4] = desk();
    let placements = [kept(hdmi), resized(dp2, 3840, 2160), kept(dp4)];

    let packed = repack(&placements).expect("a layout");

    assert_eq!(
        packed,
        [
            rect(0, 360, 1920, 1080),
            rect(1920, -720, 3840, 2160),
            rect(5760, 360, 1920, 1080)
        ]
    );
    assert_eq!(validate_layout(&packed), Ok(()));
}

/// DP-2 from 1.5 to 2.0 (1920 × 1080 logical): the gap before DP-4 closes.
#[test]
fn a_smaller_middle_output_pulls_its_right_neighbour() {
    let [hdmi, dp2, dp4] = desk();
    let placements = [kept(hdmi), resized(dp2, 1920, 1080), kept(dp4)];

    assert_eq!(
        repack(&placements),
        Ok(vec![
            rect(0, 360, 1920, 1080),
            rect(1920, 360, 1920, 1080),
            rect(3840, 360, 1920, 1080)
        ])
    );
}

/// The first output keeps its origin; the others follow from it.
#[test]
fn the_first_output_keeps_its_origin() {
    let [hdmi, dp2, dp4] = desk();
    let placements = [resized(dp2, 3840, 2160), kept(hdmi), kept(dp4)];

    assert_eq!(
        repack(&placements),
        Ok(vec![
            rect(1920, 0, 3840, 2160),
            rect(0, 1080, 1920, 1080),
            rect(5760, 1080, 1920, 1080)
        ])
    );
}

/// A centred output below a larger one stays below it, centred.
#[test]
fn a_column_stays_a_column() {
    let top = rect(0, 0, 2560, 1440);
    let bottom = rect(320, 1440, 1920, 1080);
    let placements = [resized(top, 3840, 2160), kept(bottom)];

    assert_eq!(
        repack(&placements),
        Ok(vec![rect(0, 0, 3840, 2160), rect(960, 2160, 1920, 1080)])
    );
}

/// An output aligned with its neighbour's left edge keeps that edge.
#[test]
fn a_left_aligned_neighbour_stays_left_aligned() {
    let top = rect(0, 0, 2560, 1440);
    let bottom = rect(0, 1440, 1920, 1080);
    let placements = [resized(top, 3840, 2160), kept(bottom)];

    assert_eq!(
        repack(&placements),
        Ok(vec![rect(0, 0, 3840, 2160), rect(0, 2160, 1920, 1080)])
    );
}

/// Centred outputs stay centred.
#[test]
fn a_centred_neighbour_stays_centred() {
    let left = rect(0, 0, 2000, 1000);
    let right = rect(2000, 250, 1000, 500);
    let placements = [resized(left, 2000, 1600), kept(right)];

    assert_eq!(
        repack(&placements),
        Ok(vec![rect(0, 0, 2000, 1600), rect(2000, 550, 1000, 500)])
    );
}

/// A neighbour that would only touch a corner (or nothing) after the change keeps an edge.
#[test]
fn a_neighbour_keeps_an_edge_when_the_alignment_cannot_hold() {
    let left = rect(0, 0, 1000, 1000);
    let right = rect(1000, 900, 1000, 1000);
    let placements = [resized(left, 1000, 100), kept(right)];

    let packed = repack(&placements).expect("a layout");

    assert_eq!(packed, [rect(0, 0, 1000, 100), rect(1000, 99, 1000, 1000)]);
    assert_eq!(validate_layout(&packed), Ok(()));
}

/// Outputs on top of each other are put side by side: to the right where neither centre
/// is further left, else on the side of the later one's centre.
#[test]
fn outputs_at_the_same_place_are_put_side_by_side() {
    let same = [kept(rect(0, 0, 1920, 1080)), kept(rect(0, 0, 1920, 1080))];
    assert_eq!(
        repack(&same),
        Ok(vec![rect(0, 0, 1920, 1080), rect(1920, 0, 1920, 1080)])
    );

    let smaller = [kept(rect(0, 0, 1920, 1080)), kept(rect(0, 0, 1280, 1024))];
    assert_eq!(
        repack(&smaller),
        Ok(vec![rect(0, 0, 1920, 1080), rect(-1280, 0, 1280, 1024)])
    );
}

/// A far-away output is brought next to the others, on the side it was on.
#[test]
fn a_disconnected_output_is_brought_next_to_the_others() {
    let placements = [
        kept(rect(0, 0, 1000, 1000)),
        kept(rect(0, 5000, 1000, 1000)),
    ];

    assert_eq!(
        repack(&placements),
        Ok(vec![rect(0, 0, 1000, 1000), rect(0, 1000, 1000, 1000)])
    );
}

/// An output that grows into another one's place pushes it on, away from where it hangs.
#[test]
fn a_neighbour_that_would_overlap_slides_on_past_it() {
    // A tall output on the left, two outputs stacked to its right; the upper one grows down.
    let left = rect(0, 0, 1000, 2000);
    let upper = rect(1000, 0, 1000, 1000);
    let lower = rect(1000, 1000, 1000, 1000);
    let placements = [kept(left), resized(upper, 1000, 1500), kept(lower)];

    let packed = repack(&placements).expect("a layout");

    assert_eq!(validate_layout(&packed), Ok(()));
    assert_eq!(packed[0], left);
    assert_eq!(packed[1], rect(1000, 0, 1000, 1500));
    assert_eq!(
        packed[2],
        rect(2000, 1000, 1000, 1000),
        "pushed right, past the upper one"
    );
}

#[test]
fn an_empty_output_is_refused() {
    let placements = [
        kept(rect(0, 0, 10, 10)),
        OutputPlacement {
            before: rect(10, 0, 10, 10),
            size: size(0, 10),
        },
    ];
    assert_eq!(
        repack(&placements),
        Err(RepackError::EmptyOutput { index: 1 })
    );
}

#[test]
fn a_layout_past_the_coordinate_range_is_an_overflow() {
    let left = rect(i32::MAX - 2000, 0, 1000, 1000);
    let right = rect(i32::MAX - 1000, 0, 1000, 1000);
    let placements = [resized(left, 1500, 1000), kept(right)];
    assert_eq!(repack(&placements), Err(RepackError::Overflow));
}

fn any_rect() -> impl Strategy<Value = Rect<i32, GlobalLogical>> {
    (-4000i32..4000, -4000i32..4000, 1i32..3000, 1i32..3000)
        .prop_map(|(x, y, w, h)| rect(x, y, w, h))
}

fn any_placement() -> impl Strategy<Value = OutputPlacement> {
    (any_rect(), 1i32..3000, 1i32..3000).prop_map(|(before, w, h)| resized(before, w, h))
}

/// A valid layout: arbitrary rectangles, packed.
fn any_layout() -> impl Strategy<Value = Vec<Rect<i32, GlobalLogical>>> {
    prop::collection::vec(any_rect(), 1..6).prop_map(|rects| {
        let placements: Vec<_> = rects.into_iter().map(kept).collect();
        repack(&placements).expect("in range")
    })
}

proptest! {
    #[test]
    fn repack_makes_a_valid_layout_of_the_new_sizes(
        placements in prop::collection::vec(any_placement(), 0..7),
    ) {
        let packed = repack(&placements).expect("in range");

        prop_assert_eq!(validate_layout(&packed), Ok(()));
        prop_assert_eq!(packed.len(), placements.len());
        for (rect, placement) in packed.iter().zip(&placements) {
            prop_assert_eq!(rect.size(), placement.size);
        }
        if let (Some(first), Some(placement)) = (packed.first(), placements.first()) {
            prop_assert_eq!(first.origin(), placement.before.origin());
        }
    }

    #[test]
    fn repack_is_idempotent(placements in prop::collection::vec(any_placement(), 0..7)) {
        let packed = repack(&placements).expect("in range");
        let again: Vec<_> = packed.iter().copied().map(kept).collect();
        prop_assert_eq!(repack(&again), Ok(packed));
    }

    /// A valid layout at its own sizes is left as it is, whatever its shape.
    #[test]
    fn a_valid_layout_is_kept(layout in any_layout()) {
        let placements: Vec<_> = layout.iter().copied().map(kept).collect();
        prop_assert_eq!(repack(&placements), Ok(layout));
    }

    /// Outputs in a row, left to right, stay in a row in that order at any new sizes.
    #[test]
    fn a_row_keeps_its_order(
        outputs in prop::collection::vec((100i32..3000, 100i32..3000, 0i32..100, 100i32..3000, 100i32..3000), 1..6),
        first in 0usize..6,
    ) {
        let mut x = 0;
        let mut row = Vec::new();
        for &(w, h, top, new_w, new_h) in &outputs {
            row.push(resized(rect(x, top, w, h), new_w, new_h));
            x += w;
        }
        // Any one of them may be listed first and keep its origin.
        let first = first % row.len();
        let mut order: Vec<usize> = (0..row.len()).collect();
        order.swap(0, first);
        let listed: Vec<_> = order.iter().map(|&i| row[i]).collect();

        let packed = repack(&listed).expect("in range");

        let mut by_row = vec![packed[0]; row.len()];
        for (slot, &i) in order.iter().enumerate() {
            by_row[i] = packed[slot];
        }
        for pair in by_row.windows(2) {
            prop_assert_eq!(pair[0].right(), pair[1].left());
        }
    }
}
