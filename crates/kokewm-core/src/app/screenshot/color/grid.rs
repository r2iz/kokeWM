// SPDX-License-Identifier: GPL-3.0-or-later
//! The pixels a color pick reads (m6-plan X4, 3 の 40): the 9×9 pixels of one output around
//! the pixel under a point of the desktop, as the capture engine read the output back (its
//! SDR codes: an HDR output's are its captures' SDR copy), and the color `PickColor` answers
//! of them. Pure.
//!
//! The pixel under a point is the output's physical pixel the point is in (as the screenshot's
//! `compose` samples it), found in the framebuffer through the output's transform; the grid
//! is laid out as the user sees the output, a cell the output does not have left empty. The
//! grid's pixels alone are read back ([`Grid::region`]).

use koke_geom::{Framebuffer, GlobalLogical, OutputFrame, OutputPhysical, Point, Rect, Size};

use crate::output::capture::HostImage;

/// The grid's side, in pixels (m6-plan 4.6's magnifier: 9×9; inferred).
pub(crate) const SIDE: usize = 9;
/// The center's row and column.
const MID: usize = SIDE / 2;

/// The SDR codes (red, green, blue) of the 9×9 pixels of an output around one of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Grid {
    /// Row by row, top-down as the user sees the output; `None` past its edges.
    cells: [[Option<[u8; 3]>; SIDE]; SIDE],
}

impl Grid {
    /// The part of output `frame`'s framebuffer that holds the grid around the pixel under
    /// `at`: its pixels that the output has. `None` if the output does not show `at`.
    pub(crate) fn region(
        frame: &OutputFrame,
        at: Point<f64, GlobalLogical>,
    ) -> Option<Rect<i32, Framebuffer>> {
        let physical = frame.physical_size();
        let (x, y) = pixel_under(frame, at)?;
        let span = |v: i32, extent: i32| {
            let mid = MID as i32;
            ((v - mid).max(0), v.saturating_add(mid + 1).min(extent))
        };
        let ((left, right), (top, bottom)) = (span(x, physical.w()), span(y, physical.h()));
        frame
            .transform()
            .inverse_transform_rect_in(Rect::from_edges(left, top, right, bottom).ok()?, physical)
            .ok()
    }

    /// The grid of `image` (output `frame`'s [`Self::region`] around `at`, read back) around
    /// the pixel under `at`. `None` if the output does not show `at`, or the image is not of
    /// the region's size.
    pub(crate) fn read(
        image: &HostImage,
        frame: &OutputFrame,
        at: Point<f64, GlobalLogical>,
    ) -> Option<Self> {
        let region = Self::region(frame, at).filter(|region| region.size() == image.size)?;
        let (x, y) = pixel_under(frame, at)?;
        let mut cells = [[None; SIDE]; SIDE];
        for (row, line) in cells.iter_mut().enumerate() {
            for (column, cell) in line.iter_mut().enumerate() {
                let px = x + column as i32 - MID as i32;
                let py = y + row as i32 - MID as i32;
                *cell = pixel((image, region), frame, px, py);
            }
        }
        Some(Self { cells })
    }

    /// The codes of the cell at `column` and `row` (0 to [`SIDE`] − 1, left to right and top
    /// down), if the output has that pixel.
    pub(crate) fn cell(&self, column: usize, row: usize) -> Option<[u8; 3]> {
        self.cells.get(row)?.get(column).copied().flatten()
    }

    /// The codes of the pixel under the point read: the grid's center.
    pub(crate) fn center(&self) -> [u8; 3] {
        self.cells[MID][MID].expect("the pixel under the point is the output's")
    }

    /// The color `PickColor` answers: the center's SDR codes, each from 0 to 1 (m6-plan 3 の
    /// 40: the SDR encode's value, gamma 2.2, as it is).
    pub(crate) fn color(&self) -> [f64; 3] {
        self.center().map(|code| f64::from(code) / 255.0)
    }
}

/// The physical pixel of output `frame` that `at` is in, if the output shows it.
fn pixel_under(frame: &OutputFrame, at: Point<f64, GlobalLogical>) -> Option<(i32, i32)> {
    if !frame.logical_rect().to_f64().contains_point(at) {
        return None;
    }
    let physical: Size<i32, OutputPhysical> = frame.physical_size();
    let scale = frame.scale().as_f64();
    let on_output = |v: f64, origin: i32, extent: i32| {
        ((v - f64::from(origin)) * scale)
            .floor()
            .clamp(0.0, f64::from(extent - 1)) as i32
    };
    Some((
        on_output(at.x(), frame.origin().x(), physical.w()),
        on_output(at.y(), frame.origin().y(), physical.h()),
    ))
}

/// The codes of output `frame`'s physical pixel (`x`, `y`), if the output has it, from the
/// `image` read back of its framebuffer's `region`.
fn pixel(
    (image, region): (&HostImage, Rect<i32, Framebuffer>),
    frame: &OutputFrame,
    x: i32,
    y: i32,
) -> Option<[u8; 3]> {
    let physical = frame.physical_size();
    if !(0..physical.w()).contains(&x) || !(0..physical.h()).contains(&y) {
        return None;
    }
    let one = Rect::new(Point::new(x, y), Size::new(1, 1).ok()?).ok()?;
    let in_fb = frame
        .transform()
        .inverse_transform_rect_in(one, physical)
        .ok()?;
    let column = usize::try_from(in_fb.left() - region.left()).ok()?;
    let row = usize::try_from(in_fb.top() - region.top()).ok()?;
    let start = row * image.stride + column * 4;
    image.bytes.get(start..start + 3)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use koke_geom::{Scale120, Transform};

    use super::*;

    /// An output at `origin` of `mode` at `scale` (in 120ths) turned by `transform`.
    fn output(
        origin: (i32, i32),
        mode: (i32, i32),
        scale: u32,
        transform: Transform,
    ) -> OutputFrame {
        let size = Size::<i32, Framebuffer>::new(mode.0, mode.1).unwrap();
        OutputFrame::new(
            Point::new(origin.0, origin.1),
            size,
            Scale120::from_wire(scale).unwrap(),
            transform,
        )
        .unwrap()
    }

    /// `region` of a framebuffer read back alone: its pixel (x, y) is (x, y, 7) in RGB, rows
    /// padded.
    fn read_back(region: Rect<i32, Framebuffer>) -> HostImage {
        let stride = region.width() as usize * 4 + 12;
        let mut bytes = vec![0xee; stride * region.height() as usize];
        for (row, y) in (region.top()..region.bottom()).enumerate() {
            for (column, x) in (region.left()..region.right()).enumerate() {
                let at = row * stride + column * 4;
                bytes[at..at + 3].copy_from_slice(&[x as u8, y as u8, 7]);
            }
        }
        HostImage {
            size: region.size(),
            stride,
            bytes,
        }
    }

    /// The grid of `frame` around `at`, from its region read back.
    fn grid(frame: &OutputFrame, at: Point<f64, GlobalLogical>) -> Option<Grid> {
        Grid::read(&read_back(Grid::region(frame, at)?), frame, at)
    }

    fn at(x: f64, y: f64) -> Point<f64, GlobalLogical> {
        Point::new(x, y)
    }

    /// The pixel under the point is the center, its neighbours around it as the output
    /// shows them; the answer is the center's codes over 255.
    #[test]
    fn the_center_is_the_pixel_under_the_point_and_the_answer_its_codes() {
        let frame = output((100, 50), (64, 48), 120, Transform::Normal);
        let grid = grid(&frame, at(120.5, 60.9)).expect("a grid");
        assert_eq!(grid.center(), [20, 10, 7]);
        assert_eq!(grid.cell(0, 0), Some([16, 6, 7]));
        assert_eq!(grid.cell(8, 8), Some([24, 14, 7]));
        assert_eq!(grid.cell(5, 4), Some([21, 10, 7]));
        assert_eq!(grid.color(), [20.0 / 255.0, 10.0 / 255.0, 7.0 / 255.0]);
    }

    /// At a fractional scale the point's physical pixel is its logical position times the
    /// scale, floored; the cells are physical pixels.
    #[test]
    fn the_cells_are_physical_pixels_at_the_outputs_scale() {
        let frame = output((0, 0), (60, 60), 180, Transform::Normal);
        let grid = grid(&frame, at(10.0, 20.5)).expect("a grid");
        assert_eq!(grid.center(), [15, 30, 7]);
        assert_eq!(grid.cell(3, 4), Some([14, 30, 7]));
    }

    /// Past the output's edges a cell is empty; the center never is.
    #[test]
    fn a_cell_past_the_edge_is_empty() {
        let frame = output((0, 0), (32, 32), 120, Transform::Normal);
        let grid = grid(&frame, at(1.5, 31.9)).expect("a grid");
        assert_eq!(grid.center(), [1, 31, 7]);
        assert_eq!(grid.cell(0, 4), None, "left of the output");
        assert_eq!(grid.cell(2, 4), None);
        assert_eq!(grid.cell(3, 4), Some([0, 31, 7]));
        assert_eq!(grid.cell(4, 5), None, "under the output");
        assert_eq!(grid.cell(4, 3), Some([1, 30, 7]));
        assert_eq!(grid.cell(9, 0), None, "past the grid");
    }

    /// A turned output's pixel under the point is found through its transform: on an output
    /// turned 90°, the framebuffer's last row is the screen's left column.
    #[test]
    fn a_turned_outputs_pixel_is_found_through_its_transform() {
        let frame = output((0, 0), (40, 20), 120, Transform::_90);
        assert_eq!(
            (frame.physical_size().w(), frame.physical_size().h()),
            (20, 40)
        );
        let physical = frame.physical_size();
        let one = Rect::new(Point::new(3, 5), Size::new(1, 1).unwrap()).unwrap();
        let fb = frame
            .transform()
            .inverse_transform_rect_in(one, physical)
            .unwrap();
        let expected = [fb.left() as u8, fb.top() as u8, 7];
        assert_eq!(
            expected,
            [5, 16, 7],
            "screen column 3 is framebuffer row 20 - 1 - 3"
        );
        let grid = grid(&frame, at(3.5, 5.5)).expect("a grid");
        assert_eq!(grid.center(), expected);
    }

    /// The 9×9 pixels around the point alone are read back (fewer at the output's edge), where
    /// they are in the framebuffer: every cell the output has is read, however it is turned.
    #[test]
    fn the_grids_pixels_alone_are_read_back() {
        let region = |mode, scale, transform, point| {
            let frame = output((0, 0), mode, scale, transform);
            let r = Grid::region(&frame, point).expect("a region");
            let grid = grid(&frame, point).expect("a grid");
            let cells = grid.cells.iter().flatten().flatten().count();
            assert_eq!(
                cells as i32,
                r.width() * r.height(),
                "every pixel is a cell"
            );
            (r.left(), r.top(), r.width(), r.height())
        };
        let upright = Transform::Normal;
        assert_eq!(
            region((64, 48), 120, upright, at(20.5, 10.9)),
            (16, 6, 9, 9)
        );
        assert_eq!(
            region((64, 48), 180, upright, at(10.0, 10.0)),
            (11, 11, 9, 9)
        );
        assert_eq!(region((64, 48), 120, upright, at(0.0, 0.0)), (0, 0, 5, 5));
        assert_eq!(
            region((64, 48), 120, upright, at(63.9, 47.9)),
            (59, 43, 5, 5)
        );
        assert_eq!(region((6, 5), 120, upright, at(3.0, 2.0)), (0, 0, 6, 5));
        assert_eq!(
            region((40, 20), 120, Transform::_90, at(3.5, 5.5)),
            (1, 12, 9, 8)
        );
        for turned in [Transform::_180, Transform::_270, Transform::Flipped270] {
            region((40, 20), 120, turned, at(3.5, 5.5));
        }
    }

    /// A point the output does not show, or an image of another size than the region's, reads
    /// nothing.
    #[test]
    fn nothing_is_read_off_the_output_or_of_another_size() {
        let frame = output((100, 0), (32, 32), 120, Transform::Normal);
        assert_eq!(Grid::region(&frame, at(99.9, 5.0)), None);
        assert_eq!(Grid::region(&frame, at(132.0, 5.0)), None);
        let image = read_back(Grid::region(&frame, at(110.0, 5.0)).expect("a region"));
        assert!(Grid::read(&image, &frame, at(110.0, 5.0)).is_some());
        assert_eq!(Grid::read(&image, &frame, at(99.9, 5.0)), None);
        assert_eq!(Grid::read(&image, &frame, at(101.0, 5.0)), None);
    }
}
