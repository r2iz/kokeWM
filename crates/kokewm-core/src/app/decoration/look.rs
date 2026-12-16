// SPDX-License-Identifier: GPL-3.0-or-later
//! Wayfire's look (m4-plan E7) of a decorated window in an image read back from an output,
//! as the GPU tests (`gpu_tests`) judge it: the translucent frame (#222222AA focused,
//! #333333DD not; the shadow is black over black), the window white, black past the frame,
//! the maximize button's grey disc in the title row with the maximize glyph (a square's
//! outline) or, maximized, the restore glyph (two squares, each looked at where it is alone)
//! in it; and the title's glyphs cut to the room the buttons leave, reaching near its end.
//! It reads the pixels through [`Pixels`]: without a GPU, its own L0 judges pictures painted
//! by hand (`tests`).

use koke_geom::Scale120;
use koke_render::reference::Image8;

/// A picture of an output in 8 bits a channel: a read-back [`Image8`], or one a test painted.
pub(super) trait Pixels {
    /// Its width in pixels.
    fn width(&self) -> u32;
    /// The red, green, blue and alpha of pixel (`x`, `y`).
    fn rgba(&self, x: u32, y: u32) -> [u8; 4];
}

impl Pixels for Image8 {
    fn width(&self) -> u32 {
        self.width
    }

    fn rgba(&self, x: u32, y: u32) -> [u8; 4] {
        Image8::rgba(self, x, y)
    }
}

/// The frame's insets (m6-plan 4.5: the frame's 3, and the title bar's 25 on top), in every
/// window state.
pub(super) const TOP: f64 = 28.0;
pub(super) const SIDE: f64 = 3.0;

/// From the frame's right edge, the minimize button's left and the maximize (or restore)
/// button's middle (4.5's layout: the buttons 17.5 wide, 4 apart from each other and the
/// bar's end; 126.5 and 160.75 in the frame of a 200 px wide window).
pub(super) const MINIMIZE_LEFT: f64 = 79.5;
pub(super) const MAXIMIZE_MIDDLE: (f64, f64) = (45.25, 15.5);

/// Where the restore glyph's two squares cross, from the button's middle: the front
/// square's top over the back one's left, and the back one's bottom over the front one's
/// right (both inside the maximize glyph's outline, where its square has nothing).
const RESTORE_CROSSINGS: [(f64, f64); 2] = [(-1.85, -1.85), (1.75, 1.8)];

/// Where one of the restore glyph's squares is alone, from the button's middle: the upper
/// right square's top, and the lower left one's bottom (CP-M6-R B3-2). The maximize glyph's
/// top and bottom are there too. At the five scales the pixel each falls in lies at least 3/4
/// on that stroke, for a button box 17 or 17.5 high.
const RESTORE_SQUARES: [(f64, f64); 2] = [(0.0, -3.7), (0.0, 3.6)];

/// How far short of its room's end a long title cut to it may end, in logical px: the text's
/// margin, the ellipsis's bearing and the glyph that did not fit (CP-M6-R B3-3; at most 17.0
/// at the five scales, and 41.3 for a title cut to the room before a maximize).
const TITLE_REACH: f64 = 25.0;

/// A decorated window's frame: where it is (logical px of the output) and its client's
/// size.
#[derive(Clone, Copy, Debug)]
pub(super) struct Framed {
    pub(super) at: (f64, f64),
    pub(super) client: (f64, f64),
}

impl Framed {
    pub(super) fn width(self) -> f64 {
        self.client.0 + 2.0 * SIDE
    }

    pub(super) fn height(self) -> f64 {
        self.client.1 + TOP + SIDE
    }
}

/// `c` premultiplied by `a`, over `under`, as 8 bits.
fn over(c: u8, a: u8, under: f64) -> f64 {
    let a = f64::from(a) / 255.0;
    f64::from(c) * a + under * (1.0 - a)
}

/// The pixel of `image` at logical (`x`, `y`) of `frame` at `scale`.
fn at(image: &impl Pixels, scale: Scale120, frame: Framed, x: f64, y: f64) -> [u8; 3] {
    let k = scale.as_f64();
    let px = |v: f64| ((v) * k).floor() as u32;
    let [r, g, b, _] = image.rgba(px(frame.at.0 + x), px(frame.at.1 + y));
    [r, g, b]
}

fn near(actual: [u8; 3], expected: f64, by: f64, what: &str) -> Result<(), String> {
    if actual
        .iter()
        .all(|&channel| (f64::from(channel) - expected).abs() <= by)
    {
        Ok(())
    } else {
        Err(format!("{what}: {actual:?}, not {expected:.1}"))
    }
}

/// Wayfire's look (m4-plan E7) of `frame` in `image` at `scale`, `focused` or not, with the
/// maximize button's glyph (a square's outline) or, `maximized`, the restore button's (two
/// squares): the error says what differs.
pub(super) fn wayfire_look(
    image: &impl Pixels,
    scale: Scale120,
    frame: Framed,
    focused: bool,
    maximized: bool,
) -> Result<(), String> {
    let (c, a) = if focused { (0x22, 0xAA) } else { (0x33, 0xDD) };
    let fill = over(c, a, 0.0);
    let (width, height) = (frame.width(), frame.height());
    let px = |x, y| at(image, scale, frame, x, y);
    near(px(1.5, 50.0), fill, 2.0, "the left side")?;
    near(px(width - 1.5, 50.0), fill, 2.0, "the right side")?;
    near(px(100.0, height - 1.5), fill, 2.0, "the bottom")?;
    near(px(5.0, 15.0), fill, 2.0, "the title row")?;
    near(px(SIDE + 20.0, TOP + 20.0), 255.0, 0.0, "the window")?;
    if frame.at.0 >= 5.0 {
        near(px(-5.0, 50.0), 0.0, 0.0, "past the frame")?;
    }
    let disc = over(0x99, 0x5C, fill);
    let middle = (width - MAXIMIZE_MIDDLE.0, MAXIMIZE_MIDDLE.1);
    let [r, _, b] = px(middle.0, middle.1);
    if (f64::from(r) - disc).abs() > 3.0 || b < r {
        return Err(format!(
            "the maximize button's grey disc: {r}, {b}, not {disc:.1}"
        ));
    }
    // The glyph is black at 0.135 (`#00000022`): at least 5 darker where a stroke is.
    for (dx, dy) in RESTORE_CROSSINGS {
        let [r, ..] = px(middle.0 + dx, middle.1 + dy);
        let drawn = f64::from(r) <= disc - 5.0;
        let empty = (f64::from(r) - disc).abs() <= 3.0;
        match (maximized, drawn, empty) {
            (true, true, _) | (false, _, true) => {}
            (true, ..) => {
                return Err(format!(
                    "the restore glyph's squares at ({dx}, {dy}): {r}, not below {:.1}",
                    disc - 5.0
                ));
            }
            (false, ..) => {
                return Err(format!(
                    "inside the maximize glyph's square at ({dx}, {dy}): {r}, not {disc:.1}"
                ));
            }
        }
    }
    for (dx, dy) in RESTORE_SQUARES {
        let [r, ..] = px(middle.0 + dx, middle.1 + dy);
        if f64::from(r) > disc - 5.0 {
            let what = if maximized {
                "a restore square is missing"
            } else {
                "the maximize glyph's outline is missing"
            };
            return Err(format!(
                "{what} at ({dx}, {dy}): {r}, not below {:.1}",
                disc - 5.0
            ));
        }
    }
    Ok(())
}

/// The bright pixels of `frame`'s title row (a title's glyphs: nothing else there is past
/// 128), in logical px of the frame.
fn glyphs(image: &impl Pixels, scale: Scale120, frame: Framed) -> Vec<(f64, f64)> {
    let k = scale.as_f64();
    let (left, top) = ((frame.at.0 * k) as u32, (frame.at.1 * k) as u32);
    let (right, bottom) = (
        ((frame.at.0 + frame.width()) * k).min(f64::from(image.width())) as u32,
        ((frame.at.1 + TOP) * k) as u32,
    );
    (top..bottom)
        .flat_map(|y| (left..right).map(move |x| (x, y)))
        .filter(|&(x, y)| image.rgba(x, y)[0] > 128)
        .map(|(x, y)| {
            (
                (f64::from(x) + 0.5) / k - frame.at.0,
                (f64::from(y) + 0.5) / k - frame.at.1,
            )
        })
        .collect()
}

/// A long title of `frame` in `image` at `scale`: drawn, cut to the room left of the
/// minimize button, and reaching near that room's end (within [`TITLE_REACH`]: a title cut to
/// a narrower room, as before a maximize, does not fill it). The error says what differs.
pub(super) fn title_fills_its_room(
    image: &impl Pixels,
    scale: Scale120,
    frame: Framed,
) -> Result<(), String> {
    let glyphs = glyphs(image, scale, frame);
    if glyphs.len() <= 50 {
        return Err(format!("the title is not drawn: {glyphs:?}"));
    }
    let room = frame.width() - MINIMIZE_LEFT;
    let past: Vec<_> = glyphs
        .iter()
        .filter(|&&(x, _)| x > room || x < 6.0)
        .take(40)
        .collect();
    if !past.is_empty() {
        return Err(format!(
            "the title is not cut to the room left of the minimize button: {past:?}"
        ));
    }
    let end = glyphs.iter().map(|&(x, _)| x).fold(f64::MIN, f64::max);
    if end < room - TITLE_REACH {
        return Err(format!(
            "the title ends at {end:.2}, short of its room's end {room:.2} by more than \
             {TITLE_REACH}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
