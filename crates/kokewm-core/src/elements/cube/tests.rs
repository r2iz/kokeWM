// SPDX-License-Identifier: GPL-3.0-or-later
//! A surface's commits on a face (judgment-log 146.1): as a shape and as a plane its id is
//! the same, so each starts with its kind's tag; each tells apart what its old Debug-text
//! commit did.

use koke_geom::{Homography, OutputPhysical};
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::utils::CommitCounter;

use super::{surface_plane_drawn, surface_shape_drawn};
use crate::elements::commit::commit_of;
use crate::elements::commit::oracle::{
    Moved, assert_commits_like, neighbourhood, old_debug_commit, stream,
};
use crate::elements::effect::{SdfShape, ShapePlace};

type Map = Homography<OutputPhysical, OutputPhysical>;

#[test]
fn a_surface_on_a_face_commits_by_its_kind_then_what_it_draws() {
    let (surface, shape, place) = (
        CommitCounter::sample(),
        SdfShape::sample(),
        ShapePlace::sample(),
    );
    let color = Id::new();
    let as_shape = surface_shape_drawn(surface, &shape, &place);
    let as_plane = surface_plane_drawn(surface, &place.map, [1.0; 4], Some(&color));
    assert_eq!(stream(&as_shape)[0], 0);
    assert_eq!(stream(&as_plane)[0], 1);
    assert_ne!(commit_of(&as_shape), commit_of(&as_plane));

    assert_commits_like(
        &neighbourhood(&(surface, shape, place)),
        |(surface, shape, place)| commit_of(&surface_shape_drawn(*surface, shape, place)),
        old_debug_commit,
    );
    let planes = neighbourhood(&(
        surface,
        Map::sample(),
        [0.5f32, 0.25, 0.75, 1.0],
        Some(color.clone()),
    ));
    assert_commits_like(
        &planes,
        |(surface, map, tint, color)| {
            commit_of(&surface_plane_drawn(*surface, map, *tint, color.as_ref()))
        },
        |(surface, map, tint, color)| old_debug_commit(&(surface, map, tint, color.as_ref())),
    );
}
