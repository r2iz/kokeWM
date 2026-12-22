// SPDX-License-Identifier: GPL-3.0-or-later
//! A group boundary in output pixels. A turned window can cross a face edge at
//! any angle, so cropping its unturned texture would cut the wrong corners.

use koke_geom::{OutputPhysical, Point};
use smithay::utils::{Physical, Rectangle};

use super::ShapePlace;

type Damage = Rectangle<i32, Physical>;

#[derive(Clone, Debug)]
pub(super) struct ProjectedClip([Point<f64, OutputPhysical>; 4]);

impl ProjectedClip {
    pub(super) fn for_reach(place: ShapePlace, reach: Damage) -> Option<Box<Self>> {
        let clip = place.clip?;
        let inverse = place.map.inverse();
        let (x, y) = (f64::from(reach.loc.x), f64::from(reach.loc.y));
        let (r, b) = (x + f64::from(reach.size.w), y + f64::from(reach.size.h));
        if let Some(map) = inverse
            && [(x, y), (r, y), (r, b), (x, b)].into_iter().all(|(x, y)| {
                map.map(Point::new(x, y))
                    .is_ok_and(|p| clip.contains_point(p))
            })
        {
            return None;
        }
        let corners = place
            .map
            .project(clip)
            .map_or([Point::new(0.0, 0.0); 4], |q| q.corners());
        Some(Box::new(Self(corners)))
    }

    /// Intersect damaged rows at pixel centers, merging equal spans into one scissor.
    pub(super) fn damage(&self, dst: Damage, damage: &[Damage]) -> Vec<Damage> {
        let mut result: Vec<Damage> = Vec::new();
        for d in damage {
            for row in d.loc.y..d.loc.y + d.size.h {
                let y = f64::from(dst.loc.y) + f64::from(row) + 0.5;
                let (mut left, mut right) = (f64::INFINITY, f64::NEG_INFINITY);
                for i in 0..4 {
                    let (a, b) = (self.0[i], self.0[(i + 1) % 4]);
                    if (a.y() > y) != (b.y() > y) {
                        let x = a.x() + (y - a.y()) / (b.y() - a.y()) * (b.x() - a.x());
                        left = left.min(x);
                        right = right.max(x);
                    }
                }
                let edge = |x: f64| (x - f64::from(dst.loc.x) - 0.5).ceil() as i32;
                let x = edge(left).max(d.loc.x);
                let end = edge(right).min(d.loc.x + d.size.w);
                if x >= end {
                    continue;
                }
                if let Some(last) = result.last_mut()
                    && last.loc.y + last.size.h == row
                    && last.loc.x == x
                    && last.size.w == end - x
                {
                    last.size.h += 1;
                } else {
                    result.push(Rectangle::new((x, row).into(), (end - x, 1).into()));
                }
            }
        }
        result
    }
}
