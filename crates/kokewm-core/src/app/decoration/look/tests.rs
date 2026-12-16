// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (CP-M6-R B3-2, B3-3): the judge of Wayfire's look against images painted by hand at the
//! five scales, a window placed and one maximized: the right pictures pass, and the wrong
//! ones a narrow regression would draw are refused: the restore glyph with one of its two
//! squares, the maximize button with no glyph, and a maximized window's title still cut to
//! the room of the window before it was maximized.

use koke_geom::Scale120;

use super::{
    Framed, MAXIMIZE_MIDDLE, MINIMIZE_LEFT, Pixels, SIDE, TOP, over, title_fills_its_room,
    wayfire_look,
};

/// A picture painted by hand: grey pixels, opaque.
struct Painting {
    width: u32,
    grey: Vec<u8>,
}

impl Pixels for Painting {
    fn width(&self) -> u32 {
        self.width
    }

    fn rgba(&self, x: u32, y: u32) -> [u8; 4] {
        assert!(x < self.width, "({x}, {y}) is outside the picture");
        let v = self.grey[(y * self.width + x) as usize];
        [v, v, v, 255]
    }
}

const SCALES: [u32; 5] = [120, 150, 180, 210, 240];

/// The glyph in the maximize button's disc.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Glyph {
    /// A square's outline.
    Maximize,
    /// Two squares, the upper one right of the lower one.
    Restore,
    /// The restore glyph's upper right square alone.
    UpperRightOnly,
    /// The restore glyph's lower left square alone.
    LowerLeftOnly,
    None,
}

/// The squares of `glyph`, from the button's middle (left, top, right, bottom): the box is
/// 17.5 by 17, the glyph on its middle half; the restore glyph's squares are 0.4 of its
/// shorter side, 0.1 of it apart (`elements::ui::icon`).
fn squares(glyph: Glyph) -> Vec<[f64; 4]> {
    let (w, h) = (17.5, 17.0);
    let (left, top, right, bottom) = (-w / 4.0, -h / 4.0, w / 4.0, h / 4.0);
    let (side, shift) = (h * 0.4, h * 0.1);
    let upper_right = [left + shift, top, left + shift + side, top + side];
    let lower_left = [left, top + shift, left + side, top + shift + side];
    match glyph {
        Glyph::Maximize => vec![[left, top, right, bottom]],
        Glyph::Restore => vec![upper_right, lower_left],
        Glyph::UpperRightOnly => vec![upper_right],
        Glyph::LowerLeftOnly => vec![lower_left],
        Glyph::None => Vec::new(),
    }
}

/// Whether (`x`, `y`) is on the 1.5 wide outline of `square`, inside it.
fn on_outline([l, t, r, b]: [f64; 4], x: f64, y: f64) -> bool {
    let inside = (l..=r).contains(&x) && (t..=b).contains(&y);
    inside && (x - l).min(r - x).min(y - t).min(b - y) <= 1.5
}

/// A frame painted by hand, focused, over black at `scale`: its glyph, and its title's glyphs
/// from 7 to `title_end` (logical px of the frame).
fn painted(scale: Scale120, frame: Framed, glyph: Glyph, title_end: f64) -> Painting {
    let k = scale.as_f64();
    let fill = over(0x22, 0xAA, 0.0);
    let disc = over(0x99, 0x5C, fill);
    let stroked = disc * (1.0 - f64::from(0x22_u8) / 255.0);
    let middle = (frame.width() - MAXIMIZE_MIDDLE.0, MAXIMIZE_MIDDLE.1);
    let squares = squares(glyph);
    let size = |v: f64| (v * k).ceil() as u32;
    let width = size(frame.at.0 + frame.width() + 10.0);
    let height = size(frame.at.1 + frame.height() + 10.0);
    let grey = (0..height)
        .flat_map(|py| (0..width).map(move |px| (px, py)))
        .map(|(px, py)| {
            let x = (f64::from(px) + 0.5) / k - frame.at.0;
            let y = (f64::from(py) + 0.5) / k - frame.at.1;
            let (dx, dy) = (x - middle.0, y - middle.1);
            let v = if !(0.0..frame.width()).contains(&x) || !(0.0..frame.height()).contains(&y) {
                0.0
            } else if (SIDE..frame.width() - SIDE).contains(&x)
                && (TOP..frame.height() - SIDE).contains(&y)
            {
                255.0
            } else if dx.hypot(dy) <= 8.5 {
                if squares.iter().any(|&s| on_outline(s, dx, dy)) {
                    stroked
                } else {
                    disc
                }
            } else if (7.0..title_end).contains(&x)
                && (9.0..21.0).contains(&y)
                && (x - 7.0) % 4.0 < 2.0
            {
                255.0
            } else {
                fill
            };
            v.round() as u8
        })
        .collect();
    Painting { width, grey }
}

/// The frame of a 200x60 window placed at (10, 10), and the frame of one maximized on a
/// 480x240 output at `scale`.
fn frames(scale: Scale120) -> [(Framed, bool); 2] {
    let k = scale.as_f64();
    let maximized = Framed {
        at: (0.0, 0.0),
        client: (
            (480.0 / k - 2.0 * SIDE).round(),
            (240.0 / k - TOP - SIDE).round(),
        ),
    };
    let placed = Framed {
        at: (10.0, 10.0),
        client: (200.0, 60.0),
    };
    [(placed, false), (maximized, true)]
}

/// Where a title cut to the room of `frame` ends: short of the minimize button's left by its
/// margin, the ellipsis's bearing and the glyph that did not fit (17 px, the most the product
/// leaves at the five scales; CP-M6-R B3-3).
fn cut_end(frame: Framed) -> f64 {
    frame.width() - MINIMIZE_LEFT - 17.0
}

#[test]
fn the_right_pictures_pass() {
    for wire in SCALES {
        let scale = Scale120::from_wire(wire).expect("a scale");
        for (frame, maximized) in frames(scale) {
            let glyph = if maximized {
                Glyph::Restore
            } else {
                Glyph::Maximize
            };
            let image = painted(scale, frame, glyph, cut_end(frame));
            let name = format!("{wire}, maximized {maximized}");
            wayfire_look(&image, scale, frame, true, maximized)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            title_fills_its_room(&image, scale, frame).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }
}

/// B3-2: the restore glyph with one square, and the maximize button with no glyph, are not
/// Wayfire's look.
#[test]
fn a_glyph_missing_a_square_is_refused() {
    let mut passed = Vec::new();
    for wire in SCALES {
        let scale = Scale120::from_wire(wire).expect("a scale");
        for (frame, maximized) in frames(scale) {
            let wrong: &[Glyph] = if maximized {
                &[Glyph::UpperRightOnly, Glyph::LowerLeftOnly]
            } else {
                &[Glyph::None]
            };
            for &glyph in wrong {
                let image = painted(scale, frame, glyph, cut_end(frame));
                if wayfire_look(&image, scale, frame, true, maximized).is_ok() {
                    passed.push((wire, glyph));
                }
            }
        }
    }
    assert!(passed.is_empty(), "refused: {passed:?}");
}

/// B3-3: a maximized window whose title is still cut to the room of the window before it was
/// maximized (its title not set again for its new room) is refused.
#[test]
fn a_maximized_title_cut_to_the_room_before_is_refused() {
    for wire in SCALES {
        let scale = Scale120::from_wire(wire).expect("a scale");
        let [(placed, _), (maximized, _)] = frames(scale);
        let image = painted(scale, maximized, Glyph::Restore, cut_end(placed));
        assert!(
            title_fills_its_room(&image, scale, maximized).is_err(),
            "{wire}: the title ends at {}, its room at {}",
            cut_end(placed),
            maximized.width() - MINIMIZE_LEFT
        );
    }
}
