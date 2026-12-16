// SPDX-License-Identifier: GPL-3.0-or-later
//! The pictures the text shadows' L3 reads back (`gpu_tests::text_shadows`), compared on the
//! CPU: a window's bar, a decoration's rows above its client's white, in two pictures of the
//! same output. Two pictures are compared over their bar only when both have it, of the same
//! rows (G2-7: a window drawn without its bar, or with a lower one, is not compared over a
//! part of it).

use koke_render::reference::Image8;

/// The red, green and blue of pixel (`x`, `y`).
pub(super) fn rgb(image: &Image8, x: u32, y: u32) -> [u8; 3] {
    let [r, g, b, _] = image.rgba(x, y);
    [r, g, b]
}

/// The largest difference of `a` and `b`'s channels.
pub(super) fn off(a: [u8; 3], b: [u8; 3]) -> u8 {
    a.iter()
        .zip(b)
        .map(|(&a, b)| a.abs_diff(b))
        .max()
        .unwrap_or(0)
}

/// The rows of the bar: those above the client's first row of white (a run of 100 white
/// pixels, which no glyph has); `None` if no row is (no client's white: no bar, W8-R2#11).
pub(super) fn bar_rows(image: &Image8) -> Option<u32> {
    let white_run = |y: u32| {
        let (mut best, mut run) = (0, 0);
        for x in 0..image.width {
            run = if rgb(image, x, y) == [255; 3] {
                run + 1
            } else {
                0
            };
            best = best.max(run);
        }
        best
    };
    (0..image.height).find(|&y| white_run(y) >= 100)
}

/// The rows of the bar `reference` and `got` both have; else why they cannot be compared:
/// `reference` has no bar, or `got`'s is not of the same rows.
pub(super) fn same_bar(reference: &Image8, got: &Image8) -> Result<u32, String> {
    match (bar_rows(reference), bar_rows(got)) {
        (Some(rows), Some(got)) if rows > 0 && rows == got => Ok(rows),
        (rows, got) => Err(format!("the bar's rows: {got:?}, the reference's {rows:?}")),
    }
}

/// Pixel (`x`, `y`) less `by`, if it is in the first `rows` rows of an image `width` wide.
pub(super) fn from(x: u32, y: u32, by: (i32, i32), width: u32, rows: u32) -> Option<(u32, u32)> {
    let fx = u32::try_from(i64::from(x) - i64::from(by.0)).ok()?;
    let fy = u32::try_from(i64::from(y) - i64::from(by.1)).ok()?;
    (fx < width && fy < rows).then_some((fx, fy))
}

/// Whether `moved`'s bar is `text`'s moved by `by` physical px within `codes` a channel (what
/// comes into the bar from outside it is black); else the first pixel that is not, or why the
/// bars cannot be compared ([`same_bar`]).
pub(super) fn is_moved(
    text: &Image8,
    moved: &Image8,
    by: (i32, i32),
    codes: u8,
) -> Result<(), String> {
    let rows = same_bar(text, moved)?;
    for y in 0..rows {
        for x in 0..moved.width {
            let want =
                from(x, y, by, text.width, rows).map_or([0; 3], |(fx, fy)| rgb(text, fx, fy));
            let got = rgb(moved, x, y);
            if off(got, want) > codes {
                return Err(format!("({x}, {y}): {got:?}, the text's {want:?}"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use koke_render::reference::Image8;
    use smithay::backend::allocator::Fourcc as DrmFourcc;

    use super::is_moved;
    use crate::vk_smithay::formats::fourcc_to_gpu;

    const BLACK: [u8; 4] = [0, 0, 0, 255];
    const WHITE: [u8; 4] = [255, 255, 255, 255];
    const RED: [u8; 4] = [255, 0, 0, 255];

    /// A 200x80 picture of the text shadows' L3's shape: black above row `client`, the
    /// client's white from it, and a red glyph of 4x4 px at `glyph` when given.
    fn picture(client: u32, glyph: Option<(u32, u32)>) -> Image8 {
        Image8::from_fn(200, 80, fourcc_to_gpu(DrmFourcc::Abgr8888), |x, y| {
            let in_glyph = glyph
                .is_some_and(|(gx, gy)| (gx..gx + 4).contains(&x) && (gy..gy + 4).contains(&y));
            if y >= client {
                WHITE
            } else if in_glyph {
                RED
            } else {
                BLACK
            }
        })
    }

    /// A bar of 48 rows whose glyph is the text's moved by (3, 2) px is the text moved; the
    /// text where it was is not.
    #[test]
    fn a_bar_whose_glyph_is_moved_by_the_offset_is_the_text_moved() {
        let text = picture(48, Some((20, 30)));
        assert_eq!(
            is_moved(&text, &picture(48, Some((23, 32))), (3, 2), 1),
            Ok(())
        );
        assert!(is_moved(&text, &text, (3, 2), 1).is_err());
    }

    /// G2-7: a picture of the window drawn without its bar (the client's white from the
    /// frame's top, row 20), or with a lower bar that holds the glyph moved, or a reference
    /// that has no bar, is never the text moved: the comparison does not shrink to the rows
    /// both happen to have.
    #[test]
    fn a_picture_without_the_same_bar_is_never_the_text_moved() {
        let text = picture(48, Some((20, 30)));
        let bare = picture(20, None);
        let lower = picture(36, Some((23, 32)));
        let no_bar = picture(0, None);
        for (name, reference, got) in [
            ("bare", &text, &bare),
            ("lower", &text, &lower),
            ("no bar", &no_bar, &no_bar),
        ] {
            assert!(
                is_moved(reference, got, (3, 2), 1).is_err(),
                "{name}: compared as the text moved"
            );
        }
    }

    /// W8-R2#11: a picture with no client's white at all (the window not drawn, or drawn
    /// without its client) has no bar: it is not a bar of all its rows, which two such
    /// pictures would share and be compared over.
    #[test]
    fn a_picture_with_no_white_has_no_bar() {
        let none = picture(80, Some((20, 30)));
        assert!(
            is_moved(&none, &none, (0, 0), 0).is_err(),
            "a picture without its client's white compared as a bar"
        );
    }
}
