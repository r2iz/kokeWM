// SPDX-License-Identifier: GPL-3.0-or-later
//! The magnifier of a color pick (m6-plan 4.6, X4): the 9×9 pixels read around the pointer,
//! each drawn as a square of its own color, framed, the pixel under the pointer marked, next
//! to the pointer on its output, as shapes of the output's scanout alone (X3's cover's way:
//! above every window and panel, in no capture, nor in the magnifier's own readbacks). Pure.
//!
//! It sits below and right of the pointer, clear of the arrow, and flips to the other side of
//! the pointer where it would leave the output. Its sizes and colors are inferred (S11's
//! s11-screenshot looks at them).

use koke_geom::{GlobalLogical, Point, Rect, Size};
use smithay::backend::renderer::Color32F;

use super::grid::{Grid, SIDE};
use crate::elements::scene::ScanoutShape;

/// One cell's side, in logical pixels.
pub(crate) const CELL: f64 = 11.0;
/// The frame around the cells, in logical pixels.
pub(crate) const FRAME: f64 = 2.0;
/// The magnifier's side, in logical pixels.
pub(crate) const SIZE: f64 = SIDE as f64 * CELL + 2.0 * FRAME;
/// How far from the pointer its near corner is, along each axis (clear of a 24-pixel arrow).
pub(crate) const OFFSET: f64 = 28.0;
/// The frame's color, and the outer ring of the mark (premultiplied, in the blend space).
const LIGHT: Color32F = Color32F::new(0.9, 0.9, 0.9, 1.0);
/// The inner ring of the mark around the pixel under the pointer.
const DARK: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);
/// What a cell past the output's edge shows.
const NONE: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);

/// The magnifier's shapes for `grid`, read around the pointer at `pointer`, on the output of
/// rectangle `output` (on the desktop), front to back: the mark's rings, the cells, the frame
/// (opaque squares; none overlaps another but the marks over the center cell).
pub(crate) fn shapes(
    grid: &Grid,
    pointer: Point<f64, GlobalLogical>,
    output: Rect<f64, GlobalLogical>,
) -> Vec<ScanoutShape> {
    let corner = place(pointer, output);
    let mut pieces: Vec<(Rect<f64, GlobalLogical>, Color32F)> = Vec::new();
    let inner = |column: usize, row: usize| {
        square(
            corner.x() + FRAME + column as f64 * CELL,
            corner.y() + FRAME + row as f64 * CELL,
            CELL,
        )
    };
    let mid = SIDE / 2;
    let marked = inner(mid, mid);
    pieces.extend(ring(&marked, 1.0).into_iter().map(|r| (r, LIGHT)));
    pieces.extend(
        ring(&inset(&marked, 1.0), 1.0)
            .into_iter()
            .map(|r| (r, DARK)),
    );
    for row in 0..SIDE {
        for column in 0..SIDE {
            let color = grid.cell(column, row).map_or(NONE, sdr_color);
            pieces.push((inner(column, row), color));
        }
    }
    pieces.extend(
        ring(&square(corner.x(), corner.y(), SIZE), FRAME)
            .into_iter()
            .map(|r| (r, LIGHT)),
    );
    pieces
        .into_iter()
        .map(|(rect, color)| ScanoutShape::Fill {
            rect,
            radius: 0.0,
            color,
        })
        .collect()
}

/// The magnifier's top-left corner for the pointer at `pointer` on `output`: below and right
/// of it, on its other side along an axis where it would leave the output, within the output
/// where it is too small for either; on whole logical pixels.
pub(crate) fn place(
    pointer: Point<f64, GlobalLogical>,
    output: Rect<f64, GlobalLogical>,
) -> Point<f64, GlobalLogical> {
    let along = |p: f64, start: f64, end: f64| {
        let after = (p + OFFSET).round();
        let before = (p - OFFSET - SIZE).round();
        if after + SIZE <= end {
            after
        } else if before >= start {
            before
        } else {
            (end - SIZE).max(start).round()
        }
    };
    Point::new(
        along(pointer.x(), output.left(), output.right()),
        along(pointer.y(), output.top(), output.bottom()),
    )
}

/// A cell's color: its SDR codes as the blend space has them (gamma 2.2 on BT.709, 1.0 SDR
/// white: the codes over 255), opaque.
fn sdr_color(codes: [u8; 3]) -> Color32F {
    let [r, g, b] = codes.map(|c| f32::from(c) / 255.0);
    Color32F::new(r, g, b, 1.0)
}

fn square(x: f64, y: f64, side: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(
        Point::new(x, y),
        Size::new(side, side).expect("a positive side"),
    )
    .expect("a finite square")
}

/// `rect` shrunk by `by` on each side.
fn inset(rect: &Rect<f64, GlobalLogical>, by: f64) -> Rect<f64, GlobalLogical> {
    Rect::from_edges(
        rect.left() + by,
        rect.top() + by,
        rect.right() - by,
        rect.bottom() - by,
    )
    .expect("room inside")
}

/// The ring of width `width` just inside `rect`'s edges, in four pieces that do not overlap:
/// its top and bottom rows whole, its left and right columns between them.
fn ring(rect: &Rect<f64, GlobalLogical>, width: f64) -> Vec<Rect<f64, GlobalLogical>> {
    let (l, t, r, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    [
        (l, t, r, t + width),
        (l, b - width, r, b),
        (l, t + width, l + width, b - width),
        (r - width, t + width, r, b - width),
    ]
    .into_iter()
    .map(|(l, t, r, b)| Rect::from_edges(l, t, r, b).expect("a ring piece"))
    .collect()
}

#[cfg(test)]
mod tests {
    use koke_geom::{Framebuffer, OutputFrame, Scale120, Transform};

    use super::*;
    use crate::output::capture::HostImage;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).unwrap()).unwrap()
    }

    /// The grid read at (`x`, `y`) of a 100×100 output at the origin whose pixel (x, y) is
    /// (x, y, 200).
    fn grid(x: f64, y: f64) -> Grid {
        let size = Size::<i32, Framebuffer>::new(100, 100).unwrap();
        let frame = OutputFrame::new(
            Point::new(0, 0),
            size,
            Scale120::from_wire(120).unwrap(),
            Transform::Normal,
        )
        .unwrap();
        let at = Point::new(x, y);
        let region = Grid::region(&frame, at).unwrap();
        let image = HostImage {
            size: region.size(),
            stride: region.width() as usize * 4,
            bytes: (region.top()..region.bottom())
                .flat_map(|py| (region.left()..region.right()).map(move |px| (px, py)))
                .flat_map(|(px, py)| [px as u8, py as u8, 200, 0])
                .collect(),
        };
        Grid::read(&image, &frame, at).unwrap()
    }

    /// One square of the magnifier.
    struct Square {
        rect: Rect<f64, GlobalLogical>,
        color: Color32F,
    }

    fn solids(shapes: &[ScanoutShape]) -> Vec<Square> {
        shapes
            .iter()
            .map(|s| match *s {
                ScanoutShape::Fill {
                    rect,
                    radius: 0.0,
                    color,
                } => Square { rect, color },
                other => panic!("a square: {other:?}"),
            })
            .collect()
    }

    /// Below and right of the pointer, clear of it; flipped along an axis where it would
    /// leave the output; within an output too small for either side.
    #[test]
    fn it_sits_below_and_right_of_the_pointer_and_flips_at_the_edges() {
        let output = rect(0.0, 0.0, 1280.0, 800.0);
        assert_eq!(
            place(Point::new(100.4, 200.6), output),
            Point::new(128.0, 229.0)
        );
        let right = place(Point::new(1250.0, 200.0), output);
        assert_eq!(right, Point::new(1250.0 - OFFSET - SIZE, 228.0));
        let corner = place(Point::new(1250.0, 790.0), output);
        assert_eq!(
            corner,
            Point::new(1250.0 - OFFSET - SIZE, 790.0 - OFFSET - SIZE)
        );
        let small = rect(2000.0, 0.0, 150.0, 120.0);
        let inside = place(Point::new(2075.0, 60.0), small);
        assert_eq!(inside, Point::new(2000.0 + 150.0 - SIZE, 120.0 - SIZE));
        for (pointer, output) in [
            (Point::new(100.4, 200.6), output),
            (Point::new(1250.0, 790.0), output),
        ] {
            let corner = place(pointer, output);
            let shown = rect(corner.x(), corner.y(), SIZE, SIZE);
            assert!(!shown.contains_point(pointer), "clear of the pointer");
            assert_eq!(shown.intersection(&output), Some(shown), "on the output");
        }
    }

    /// 81 cells of the grid's colors (the codes over 255, opaque; black past the output's
    /// edge), the pixel under the pointer marked by two rings inside its cell, a frame; front
    /// to back the marks, the cells, the frame.
    #[test]
    fn its_cells_show_the_grids_codes_and_the_center_is_marked() {
        let grid = grid(1.0, 50.0);
        let shapes = shapes(&grid, Point::new(1.5, 50.5), rect(0.0, 0.0, 100.0, 100.0));
        let solids = solids(&shapes);
        assert_eq!(solids.len(), 4 + 4 + 81 + 4);
        let cells = &solids[8..8 + 81];
        let corner = place(Point::new(1.5, 50.5), rect(0.0, 0.0, 100.0, 100.0));
        for (n, cell) in cells.iter().enumerate() {
            let (column, row) = (n % SIDE, n / SIDE);
            assert_eq!(
                cell.rect,
                rect(
                    corner.x() + FRAME + column as f64 * CELL,
                    corner.y() + FRAME + row as f64 * CELL,
                    CELL,
                    CELL
                )
            );
            let expected = match grid.cell(column, row) {
                Some([r, g, b]) => [r, g, b].map(|c| f32::from(c) / 255.0),
                None => [0.0; 3],
            };
            let [r, g, b, a] = cell.color.components();
            assert_eq!(([r, g, b], a), (expected, 1.0), "cell ({column}, {row})");
        }
        assert_eq!(grid.cell(0, 4), None, "left of the output");
        let center = cells[4 * SIDE + 4].rect;
        for mark in &solids[..8] {
            assert_eq!(
                mark.rect.intersection(&center),
                Some(mark.rect),
                "the marks are inside the center's cell"
            );
        }
        let frame = rect(corner.x(), corner.y(), SIZE, SIZE);
        for piece in &solids[89..] {
            assert_eq!(piece.rect.intersection(&frame), Some(piece.rect));
            assert!(
                cells
                    .iter()
                    .all(|c| c.rect.intersection(&piece.rect).is_none()),
                "the frame is around the cells"
            );
        }
    }
}
