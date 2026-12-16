// SPDX-License-Identifier: GPL-3.0-or-later
use koke_geom::{GlobalLogical, Point, Rect, Size};
use proptest::prelude::*;

use super::{PopupArea, PopupPlacement, place_ime_popup};

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect<i32, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rectangle")
}

fn size(w: i32, h: i32) -> Size<i32, GlobalLogical> {
    Size::new(w, h).expect("a size")
}

fn at(output: usize, x: i32, y: i32) -> Option<PopupPlacement<usize>> {
    Some(PopupPlacement {
        output,
        position: Point::new(x, y),
    })
}

/// The user's DP-2 at scale 1.5 (3840x2160) right of a 1920x1080 output, both from y 0.
fn two_outputs() -> [PopupArea<usize>; 2] {
    [
        PopupArea {
            output: 0,
            area: rect(0, 0, 1920, 1080),
        },
        PopupArea {
            output: 1,
            area: rect(1920, 0, 2560, 1440),
        },
    ]
}

#[test]
fn the_popup_goes_below_the_cursor() {
    assert_eq!(
        place_ime_popup(rect(100, 200, 2, 20), size(300, 200), &two_outputs()),
        at(0, 100, 220)
    );
}

#[test]
fn the_popup_flips_above_the_cursor_without_room_below() {
    assert_eq!(
        place_ime_popup(rect(100, 1000, 2, 20), size(300, 200), &two_outputs()),
        at(0, 100, 800)
    );
}

#[test]
fn the_popup_slides_back_from_the_edge() {
    assert_eq!(
        place_ime_popup(rect(1850, 200, 2, 20), size(300, 200), &two_outputs()),
        at(0, 1620, 220)
    );
}

#[test]
fn a_tall_popup_goes_beside_the_cursor_when_neither_above_nor_below_has_room() {
    let short = [PopupArea {
        output: 0,
        area: rect(0, 0, 1000, 300),
    }];
    assert_eq!(
        place_ime_popup(rect(100, 120, 2, 60), size(200, 200), &short),
        at(0, 102, 100)
    );
    assert_eq!(
        place_ime_popup(rect(900, 120, 2, 60), size(200, 200), &short),
        at(0, 700, 100),
        "left of it where the right has no room"
    );
}

#[test]
fn the_popup_covers_the_cursor_only_when_nothing_else_fits() {
    let small = [PopupArea {
        output: 0,
        area: rect(0, 0, 300, 300),
    }];
    assert_eq!(
        place_ime_popup(rect(140, 140, 20, 20), size(250, 250), &small),
        at(0, 50, 50)
    );
}

#[test]
fn the_popup_is_on_the_output_with_the_cursors_centre() {
    // The caret straddles the boundary; its centre is on DP-2.
    assert_eq!(
        place_ime_popup(rect(1918, 500, 4, 20), size(300, 200), &two_outputs()),
        at(1, 1920, 520)
    );
    assert_eq!(
        place_ime_popup(rect(1917, 500, 4, 20), size(300, 200), &two_outputs()),
        at(0, 1620, 520)
    );
}

#[test]
fn a_cursor_off_every_output_takes_the_nearest() {
    let areas = [
        PopupArea {
            output: 0,
            area: rect(0, 0, 100, 100),
        },
        PopupArea {
            output: 1,
            area: rect(200, 0, 100, 100),
        },
    ];
    assert_eq!(
        place_ime_popup(rect(170, 50, 2, 10), size(50, 20), &areas),
        at(1, 200, 60)
    );
    assert_eq!(
        place_ime_popup(rect(120, 50, 2, 10), size(50, 20), &areas),
        at(0, 50, 60)
    );
}

#[test]
fn an_empty_cursor_is_a_caret() {
    let one = [PopupArea {
        output: 0,
        area: rect(0, 0, 400, 100),
    }];
    // A zero-high caret at y 99: below has no room, so the popup goes above it.
    assert_eq!(
        place_ime_popup(rect(10, 99, 0, 0), size(50, 50), &one),
        at(0, 10, 49)
    );
    // A zero-wide caret at x 40 with no room above or below: the popup starts right of it.
    let low = [PopupArea {
        output: 0,
        area: rect(0, 0, 100, 30),
    }];
    assert_eq!(
        place_ime_popup(rect(40, 5, 0, 20), size(20, 30), &low),
        at(0, 41, 0)
    );
}

#[test]
fn a_popup_larger_than_the_output_starts_at_its_corner() {
    assert_eq!(
        place_ime_popup(rect(100, 200, 2, 20), size(3000, 2000), &two_outputs()),
        at(0, 0, 0)
    );
}

#[test]
fn without_outputs_there_is_no_place() {
    assert_eq!(
        place_ime_popup::<usize>(rect(0, 0, 1, 1), size(10, 10), &[]),
        None
    );
}

/// A rectangle in i64, so that no sum overflows in the oracles.
#[derive(Copy, Clone, Debug)]
struct Rect64 {
    x: i64,
    y: i64,
    w: i64,
    h: i64,
}

fn r64(r: Rect<i32, GlobalLogical>) -> Rect64 {
    Rect64 {
        x: r.left().into(),
        y: r.top().into(),
        w: r.width().into(),
        h: r.height().into(),
    }
}

impl Rect64 {
    fn inside(&self, outer: &Rect64) -> bool {
        self.x >= outer.x
            && self.y >= outer.y
            && self.x + self.w <= outer.x + outer.w
            && self.y + self.h <= outer.y + outer.h
    }

    fn overlaps(&self, other: &Rect64) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }

    fn contains(&self, (px, py): (i64, i64)) -> bool {
        self.x <= px && px < self.x + self.w && self.y <= py && py < self.y + self.h
    }

    /// The squared distance from the point to the rectangle (0 inside).
    fn distance2(&self, (px, py): (i64, i64)) -> i64 {
        let dx = (self.x - px).max(px - (self.x + self.w)).max(0);
        let dy = (self.y - py).max(py - (self.y + self.h)).max(0);
        dx * dx + dy * dy
    }
}

/// The cursor as the placement treats it: at least one pixel wide and high.
fn caret64(cursor: Rect<i32, GlobalLogical>) -> Rect64 {
    let c = r64(cursor);
    Rect64 {
        w: c.w.max(1),
        h: c.h.max(1),
        ..c
    }
}

fn centre(c: &Rect64) -> (i64, i64) {
    (c.x + c.w / 2, c.y + c.h / 2)
}

fn any_rect(
    origin: std::ops::Range<i32>,
    extent: std::ops::Range<i32>,
) -> impl Strategy<Value = Rect<i32, GlobalLogical>> {
    (origin.clone(), origin, extent.clone(), extent).prop_filter_map("fits i32", |(x, y, w, h)| {
        Rect::new(Point::new(x, y), Size::new(w, h).ok()?).ok()
    })
}

fn any_areas(
    origin: std::ops::Range<i32>,
    extent: std::ops::Range<i32>,
) -> impl Strategy<Value = Vec<PopupArea<usize>>> {
    prop::collection::vec(any_rect(origin, extent), 1..4).prop_map(|rects| {
        rects
            .into_iter()
            .enumerate()
            .map(|(output, area)| PopupArea { output, area })
            .collect()
    })
}

proptest! {
    /// The popup is on the area with the cursor's centre (the nearest without one), inside
    /// it whenever it fits, and off the cursor whenever some place inside it is.
    #[test]
    fn the_popup_stays_inside_the_output_and_off_the_cursor(
        areas in any_areas(-5000..5000, 1..3000),
        cursor in any_rect(-6000..6000, 0..80),
        w in 1..3200i32,
        h in 1..3200i32,
    ) {
        let placed = place_ime_popup(cursor, size(w, h), &areas).expect("a place");
        let area = r64(areas[placed.output].area);
        let caret = caret64(cursor);
        let at = centre(&caret);
        let best = areas
            .iter()
            .map(|a| r64(a.area).distance2(at))
            .min()
            .expect("areas");
        prop_assert_eq!(area.distance2(at), best, "the output with or nearest the cursor");
        if areas.iter().any(|a| r64(a.area).contains(at)) {
            prop_assert!(area.contains(at));
        }

        let popup = Rect64 {
            x: placed.position.x().into(),
            y: placed.position.y().into(),
            w: w.into(),
            h: h.into(),
        };
        let fits = popup.w <= area.w && popup.h <= area.h;
        if fits {
            prop_assert!(popup.inside(&area), "{popup:?} outside {area:?}");
        }
        // Off the cursor some place inside the area is, if the popup fits above, below,
        // left or right of the cursor within the area.
        let room_below = area.y + area.h - (caret.y + caret.h).max(area.y);
        let room_above = caret.y.min(area.y + area.h) - area.y;
        let room_right = area.x + area.w - (caret.x + caret.w).max(area.x);
        let room_left = caret.x.min(area.x + area.w) - area.x;
        let avoidable = fits
            && (popup.h <= room_below
                || popup.h <= room_above
                || popup.w <= room_right
                || popup.w <= room_left);
        if avoidable {
            prop_assert!(!popup.overlaps(&caret), "{popup:?} covers {caret:?} in {area:?}");
        }
    }

    /// In a small world every place is tried: if any place inside the area misses the
    /// cursor, the popup misses it.
    #[test]
    fn the_popup_misses_the_cursor_if_any_place_does(
        area in any_rect(0..20, 1..30),
        cursor in any_rect(-5..45, 0..12),
        w in 1..30i32,
        h in 1..30i32,
    ) {
        let areas = [PopupArea { output: 0usize, area }];
        let placed = place_ime_popup(cursor, size(w, h), &areas).expect("a place");
        let area = r64(area);
        let caret = caret64(cursor);
        let popup = Rect64 {
            x: placed.position.x().into(),
            y: placed.position.y().into(),
            w: w.into(),
            h: h.into(),
        };
        let some_place_misses = (area.x..=area.x + area.w - popup.w).any(|x| {
            (area.y..=area.y + area.h - popup.h)
                .any(|y| !Rect64 { x, y, ..popup }.overlaps(&caret))
        });
        if popup.w <= area.w && popup.h <= area.h {
            prop_assert!(popup.inside(&area));
        }
        if some_place_misses {
            prop_assert!(!popup.overlaps(&caret), "{popup:?} covers {caret:?} in {area:?}");
        }
    }
}
