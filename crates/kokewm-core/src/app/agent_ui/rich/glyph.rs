// SPDX-License-Identifier: GPL-3.0-or-later
//! The controls' own pictures, drawn as shapes: no image from an app or a theme takes part.

use koke_geom::{OutputPhysical, Point, Rect};
use smithay::backend::renderer::Color32F;

use crate::elements::effect::{Radii, RoundedArea, SdfShape};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app::agent_ui) enum Glyph {
    Pointer,
    Eye,
    Display,
    Window,
}

impl Glyph {
    const ALL: [Self; 4] = [Self::Pointer, Self::Eye, Self::Display, Self::Window];

    /// Its name as an image of the tree, and the color it is drawn in.
    pub(super) fn key(self, color: koke_ui::Color) -> Vec<u8> {
        let mut key = vec![self as u8];
        key.extend(color.rgba());
        key
    }

    pub(super) fn of_key(key: &[u8]) -> Option<(Self, koke_ui::Color)> {
        let (&kind, color) = key.split_first()?;
        let glyph = *Self::ALL.get(usize::from(kind))?;
        Some((
            glyph,
            koke_ui::Color(u32::from_be_bytes(color.try_into().ok()?)),
        ))
    }

    /// Its strokes in `room`, on a grid of 24 by 24.
    pub(super) fn shapes(self, room: Rect<f64, OutputPhysical>, color: Color32F) -> Vec<SdfShape> {
        let unit = room.width().min(room.height()) / 24.;
        let pen = Pen {
            x: room.left() + (room.width() - 24. * unit) / 2.,
            y: room.top() + (room.height() - 24. * unit) / 2.,
            unit,
            color,
        };
        match self {
            Self::Pointer => pen.lines(&[
                (6., 3.5),
                (6., 18.),
                (9.9, 14.3),
                (12.6, 20.2),
                (15.2, 19.),
                (12.5, 13.3),
                (17.8, 13.3),
                (6., 3.5),
            ]),
            Self::Eye => {
                let lid = |bend: f64| -> Vec<(f64, f64)> {
                    (0..=10)
                        .map(|i| {
                            let t = f64::from(i) / 10.;
                            (2.5 + 19. * t, 12. + 4. * t * (1. - t) * bend)
                        })
                        .collect()
                };
                let mut shapes = pen.lines(&lid(-6.5));
                shapes.extend(pen.lines(&lid(6.5)));
                shapes.extend(pen.disc((12., 12.), 2.9));
                shapes
            }
            Self::Display => {
                let mut shapes: Vec<_> = pen.frame((2.5, 4.), (21.5, 16.5)).into_iter().collect();
                shapes.extend(pen.lines(&[(12., 16.5), (12., 20.)]));
                shapes.extend(pen.lines(&[(8., 20.), (16., 20.)]));
                shapes
            }
            Self::Window => {
                let mut shapes: Vec<_> = pen.frame((3., 4.), (21., 20.)).into_iter().collect();
                shapes.extend(pen.lines(&[(4., 9.), (20., 9.)]));
                shapes
            }
        }
    }
}

struct Pen {
    x: f64,
    y: f64,
    unit: f64,
    color: Color32F,
}

impl Pen {
    const WIDTH: f64 = 1.8;

    fn at(&self, (x, y): (f64, f64)) -> Point<f64, OutputPhysical> {
        Point::new(self.x + x * self.unit, self.y + y * self.unit)
    }

    fn lines(&self, points: &[(f64, f64)]) -> Vec<SdfShape> {
        points
            .windows(2)
            .map(|ends| SdfShape::Segment {
                from: self.at(ends[0]),
                to: self.at(ends[1]),
                width: Self::WIDTH * self.unit,
                color: self.color,
            })
            .collect()
    }

    fn area(&self, from: (f64, f64), to: (f64, f64), radius: f64) -> Option<RoundedArea> {
        let (from, to) = (self.at(from), self.at(to));
        Some(RoundedArea {
            rect: Rect::from_edges(from.x(), from.y(), to.x(), to.y()).ok()?,
            radii: Radii([radius * self.unit; 4]),
        })
    }

    fn frame(&self, from: (f64, f64), to: (f64, f64)) -> Option<SdfShape> {
        Some(SdfShape::Border {
            area: self.area(from, to, 3.)?,
            width: Self::WIDTH * self.unit,
            color: self.color,
        })
    }

    fn disc(&self, (x, y): (f64, f64), r: f64) -> Option<SdfShape> {
        Some(SdfShape::Fill {
            area: self.area((x - r, y - r), (x + r, y + r), r)?,
            color: self.color,
        })
    }
}
