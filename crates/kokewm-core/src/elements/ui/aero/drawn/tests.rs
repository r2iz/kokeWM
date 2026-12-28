// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of what a glass drawn through its mask may cover: wherever the renderer's mesh brings a
//! part of the window's picture.

use koke_geom::{Affine2, Framebuffer, Point};
use koke_render::ops::{MESH_CELLS, MeshPart as RenderedPart, MeshSurface, SqueezeLead};

use super::*;
use crate::elements::effect::{MeshShape, Radii};

fn rect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, OutputPhysical> {
    Rect::from_edges(l, t, r, b).expect("a rectangle")
}

/// Every point that the renderer's grid of flat cells draws of a part lies in what
/// [`MaskReach::of`] tells of it, a squeeze's turned by its placement too.
#[test]
fn a_part_of_the_picture_is_within_its_reach_wherever_the_mesh_draws_it() {
    let (frame, picture) = (
        rect(100.0, 80.0, 500.0, 380.0),
        rect(84.0, 60.0, 520.0, 400.0),
    );
    let into = rect(700.0, 560.0, 760.0, 600.0);
    let on = |r: Rect<f64, OutputPhysical>| {
        Rect::<f64, Framebuffer>::from_edges(r.left(), r.top(), r.right(), r.bottom()).unwrap()
    };
    let map = Affine2::translation(-300.0, -230.0)
        .then(&Affine2::rotation(0.5))
        .then(&Affine2::translation(300.0, 230.0));
    let whole = MeshPart::of(picture, frame).expect("a part");
    for t in [0.05, 0.4, 0.8] {
        let reach = MaskReach::Bent(Rc::new(BentPicture {
            mesh: MeshEffect {
                shape: MeshShape::Squeeze {
                    from: frame,
                    to: into,
                    t,
                    leads: SqueezeLead::Bottom,
                },
                map,
                part: whole,
                size: picture.size(),
                radii: Radii::SQUARE,
                tint: [1.0; 4],
                adapt: None,
            },
            frame,
            size: picture.size(),
        }));
        let surface = MeshSurface::squeeze(on(frame), on(into), t, SqueezeLead::Bottom)
            .part(RenderedPart {
                u: whole.u,
                v: whole.v,
            })
            .mapped(&Affine2::from_rows(map.rows()));
        for part in [(84, 60, 436, 26), (84, 60, 4, 340), (301, 233, 3, 5)] {
            let part = Rectangle::new((part.0, part.1).into(), (part.2, part.3).into());
            let there = reach.of(part).expect("drawn").to_f64();
            // Where the grid's flat cells put the points of the part, bilinear in each.
            for (i, j) in (0..=8).flat_map(|i| (0..=8).map(move |j| (i, j))) {
                let x = f64::from(part.loc.x) + f64::from(part.size.w * i) / 8.0;
                let y = f64::from(part.loc.y) + f64::from(part.size.h * j) / 8.0;
                let cells = f64::from(MESH_CELLS);
                let u = (x - picture.left()) / picture.width() * cells;
                let v = (y - picture.top()) / picture.height() * cells;
                let (cu, cv) = (u.floor().min(cells - 1.0), v.floor().min(cells - 1.0));
                let corner = |a: f64, b: f64| surface.point((cu + a) / cells, (cv + b) / cells);
                let (fu, fv) = (u - cu, v - cv);
                let mix = |a: Point<f64, Framebuffer>, b: Point<f64, Framebuffer>, t: f64| {
                    Point::new(a.x() + (b.x() - a.x()) * t, a.y() + (b.y() - a.y()) * t)
                };
                let p = mix(
                    mix(corner(0.0, 0.0), corner(1.0, 0.0), fu),
                    mix(corner(0.0, 1.0), corner(1.0, 1.0), fu),
                    fv,
                );
                let held = (there.loc.x..=there.loc.x + there.size.w).contains(&p.x())
                    && (there.loc.y..=there.loc.y + there.size.h).contains(&p.y());
                assert!(held, "t {t}: {part:?}'s {p:?} is not in {there:?}");
            }
        }
    }
}

/// A user's shader puts any of the picture anywhere it draws.
#[test]
fn a_shaders_picture_reaches_all_it_draws() {
    let all = Rectangle::new((3, 4).into(), (50, 60).into());
    let part = Rectangle::new((900, 900).into(), (1, 1).into());
    assert_eq!(MaskReach::Anywhere(all).of(part), Some(all));
}
