// SPDX-License-Identifier: GPL-3.0-or-later
//! The layout of an upload's staging memory (m3-plan Z4): the rows of each rectangle packed
//! one after another, `width * bpp` bytes each, the rectangles in order; and those rows as
//! the caller fills them, so that a source (a client's shm pool) is copied into staging
//! memory directly.

use std::mem;

use crate::submit::PxRect;

/// A rectangle of an upload and where its first row starts in the staging memory.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Placed {
    pub(crate) rect: PxRect,
    pub(crate) offset: u64,
}

/// Where the rows of an upload's rectangles lie in its staging memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UploadLayout {
    placed: Vec<Placed>,
    bpp: u32,
    len: usize,
}

impl UploadLayout {
    /// The layout of `rects` (inside their image, not empty) of `bpp`-byte pixels; `None`
    /// if the bytes overflow.
    pub(crate) fn new(rects: &[PxRect], bpp: u32) -> Option<Self> {
        let mut placed = Vec::with_capacity(rects.len());
        let mut len = 0usize;
        for &rect in rects {
            let bytes = usize::try_from(u64::from(rect.width) * u64::from(bpp))
                .ok()?
                .checked_mul(usize::try_from(rect.height).ok()?)?;
            placed.push(Placed {
                rect,
                offset: u64::try_from(len).ok()?,
            });
            len = len.checked_add(bytes)?;
        }
        Some(Self { placed, bpp, len })
    }

    /// The bytes of every row.
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// The rectangles in order, with the offsets of their first rows.
    pub(crate) fn placed(&self) -> &[Placed] {
        &self.placed
    }

    /// The rows of `bytes` (the staging memory, [`len`](Self::len) bytes) in order: each
    /// rectangle's rows from the top. `filled` is set once the last row was handed out.
    pub(crate) fn rows<'a>(&'a self, bytes: &'a mut [u8], filled: &'a mut bool) -> StagingRows<'a> {
        *filled = false;
        StagingRows {
            placed: &self.placed,
            bpp: self.bpp,
            stride: None,
            rest: bytes,
            line: 0,
            filled,
        }
    }

    /// [`rows`](Self::rows), those that a source of `stride` bytes a row holds without gaps
    /// in one piece.
    pub(crate) fn rows_from<'a>(
        &'a self,
        stride: usize,
        bytes: &'a mut [u8],
        filled: &'a mut bool,
    ) -> StagingRows<'a> {
        StagingRows {
            stride: Some(stride),
            ..self.rows(bytes, filled)
        }
    }
}

/// One row of an upload's staging memory: the caller fills `bytes` with the pixels of the
/// image's row `y` from column `x` on (`bytes.len()` is the rectangle's width times the
/// bytes of a pixel). From [`UploadStaging::rows_from`](crate::UploadStaging::rows_from), it
/// may go on with the whole rows after `y`.
#[derive(Debug, PartialEq, Eq)]
pub struct StagingRow<'a> {
    /// The image column of the row's first pixel.
    pub x: u32,
    /// The image row.
    pub y: u32,
    /// The row's bytes in the staging memory.
    pub bytes: &'a mut [u8],
}

/// The rows of an upload's staging memory, in order: each rectangle's rows from the top
/// ([`UploadStaging::rows`](crate::UploadStaging::rows),
/// [`UploadStaging::rows_from`](crate::UploadStaging::rows_from)). Never panics, so a copy out of
/// memory that faults into a signal guard (a client's shm pool) may iterate it inside that
/// guard.
#[derive(Debug)]
pub struct StagingRows<'a> {
    placed: &'a [Placed],
    bpp: u32,
    /// The bytes from a row of the source to the next, to join the rows it holds without
    /// gaps.
    stride: Option<usize>,
    rest: &'a mut [u8],
    line: u32,
    filled: &'a mut bool,
}

impl<'a> Iterator for StagingRows<'a> {
    type Item = StagingRow<'a>;

    fn next(&mut self) -> Option<StagingRow<'a>> {
        loop {
            let Some((first, others)) = self.placed.split_first() else {
                *self.filled = true;
                return None;
            };
            let r = first.rect;
            if self.line == r.height {
                (self.placed, self.line) = (others, 0);
                continue;
            }
            let width = usize::try_from(u64::from(r.width) * u64::from(self.bpp)).ok()?;
            let joined = r.x == 0 && self.stride == Some(width);
            let lines = if joined { r.height - self.line } else { 1 };
            let len = width.checked_mul(usize::try_from(lines).ok()?)?;
            let (bytes, rest) = mem::take(&mut self.rest).split_at_mut_checked(len)?;
            self.rest = rest;
            let y = u32::try_from(r.y).ok()?.checked_add(self.line)?;
            self.line += lines;
            return Some(StagingRow {
                x: u32::try_from(r.x).ok()?,
                y,
                bytes,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Placed, UploadLayout};
    use crate::submit::PxRect;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> PxRect {
        PxRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn rectangles_are_packed_row_after_row() {
        let layout = UploadLayout::new(&[rect(1, 2, 3, 2), rect(0, 7, 1, 4)], 4).expect("a layout");
        assert_eq!(layout.len(), 3 * 2 * 4 + 4 * 4);
        assert_eq!(
            layout.placed(),
            [
                Placed {
                    rect: rect(1, 2, 3, 2),
                    offset: 0
                },
                Placed {
                    rect: rect(0, 7, 1, 4),
                    offset: 24
                }
            ]
        );
    }

    #[test]
    fn a_layout_past_the_address_space_is_none() {
        let huge = rect(0, 0, u32::MAX, u32::MAX);
        assert_eq!(UploadLayout::new(&[huge, huge, huge], 4), None);
    }

    /// Each row is handed out once, in order, at its place and of its rectangle's width;
    /// writing every row fills the staging memory exactly.
    #[test]
    fn rows_cover_the_staging_memory_in_order() {
        let layout = UploadLayout::new(&[rect(1, 2, 3, 2), rect(0, 7, 1, 4)], 4).expect("a layout");
        let mut bytes = vec![0u8; layout.len()];
        let mut filled = false;
        let mut seen = Vec::new();
        for (i, row) in layout.rows(&mut bytes, &mut filled).enumerate() {
            seen.push((row.x, row.y, row.bytes.len()));
            row.bytes.fill(i as u8 + 1);
        }
        assert!(filled, "every row was handed out");
        assert_eq!(
            seen,
            [
                (1, 2, 12),
                (1, 3, 12),
                (0, 7, 4),
                (0, 8, 4),
                (0, 9, 4),
                (0, 10, 4)
            ]
        );
        let expected: Vec<u8> = [1, 2]
            .into_iter()
            .flat_map(|v| [v; 12])
            .chain([3, 4, 5, 6].into_iter().flat_map(|v| [v; 4]))
            .collect();
        assert_eq!(bytes, expected);
    }

    /// Rows that the source holds one right after another come in one piece: those of a
    /// rectangle from column 0 whose width is the source's stride. The others come one by one.
    #[test]
    fn rows_that_the_source_holds_without_gaps_come_in_one_piece() {
        let rects = [rect(0, 2, 3, 4), rect(1, 7, 3, 2), rect(0, 9, 2, 2)];
        let layout = UploadLayout::new(&rects, 4).expect("a layout");
        let pieces = |stride| {
            let mut bytes = vec![0u8; layout.len()];
            let mut filled = false;
            let seen: Vec<_> = layout
                .rows_from(stride, &mut bytes, &mut filled)
                .map(|row| (row.x, row.y, row.bytes.len()))
                .collect();
            assert!(filled, "every row was handed out");
            assert_eq!(seen.iter().map(|s| s.2).sum::<usize>(), layout.len());
            seen
        };
        assert_eq!(
            pieces(12),
            [(0, 2, 48), (1, 7, 12), (1, 8, 12), (0, 9, 8), (0, 10, 8)]
        );
        assert_eq!(pieces(16).len(), 8, "every row has padding behind it");
    }

    #[test]
    fn rows_left_unvisited_are_not_filled() {
        let layout = UploadLayout::new(&[rect(0, 0, 2, 3)], 4).expect("a layout");
        let mut bytes = vec![0u8; layout.len()];
        let mut filled = true;
        let taken = layout.rows(&mut bytes, &mut filled).take(3).count();
        assert_eq!(taken, 3);
        assert!(!filled, "the end was not reached");
    }

    /// Staging memory shorter than the layout (a caller's error) ends the rows early,
    /// without a panic, and is not filled.
    #[test]
    fn short_memory_ends_the_rows_without_a_panic() {
        let layout = UploadLayout::new(&[rect(0, 0, 2, 3)], 4).expect("a layout");
        let mut bytes = vec![0u8; layout.len() - 1];
        let mut filled = false;
        assert_eq!(layout.rows(&mut bytes, &mut filled).count(), 2);
        assert!(!filled);
        assert_eq!(layout.rows_from(8, &mut bytes, &mut filled).count(), 0);
        assert!(!filled);
    }
}
