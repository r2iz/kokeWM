// SPDX-License-Identifier: GPL-3.0-or-later
//! The commits of fx's planes and meshes take the bits of what they draw (judgment-log
//! 146.1): each tells apart exactly what its old text commit did.

use koke_color::OutputAdapt;
use koke_geom::{Homography, OutputPhysical};
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::utils::CommitCounter;

use super::{crossfade_commit, layer_plane_commit, mesh_commit, plane_commit};
use crate::elements::color::adapt_key;
use crate::elements::commit::oracle::{Moved, assert_commits_like, neighbourhood};
use crate::elements::effect::MeshEffect;

type Map = Homography<OutputPhysical, OutputPhysical>;

/// A commit of the hash of `text`, then of `tail` (the old formulas' shape).
fn old_commit(text: String, tail: impl std::hash::Hash) -> CommitCounter {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    tail.hash(&mut hasher);
    CommitCounter::from(hasher.finish() as usize)
}

/// [`mesh_commit`] before judgment-log 146.1 (its text alone).
fn old_mesh_commit(content: impl std::fmt::Debug, effect: &MeshEffect) -> CommitCounter {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    format!("{content:?} {effect:?}").hash(&mut hasher);
    CommitCounter::from(hasher.finish() as usize)
}

#[test]
fn a_meshs_commit_commits_apart_what_the_text_told_apart() {
    // A layer's revision, then a surface's commit and its color's id.
    assert_commits_like(
        &neighbourhood(&(5u64, MeshEffect::sample())),
        |(revision, effect)| mesh_commit(*revision, effect),
        |(revision, effect)| old_mesh_commit(revision, effect),
    );
    for color in [None, Some(Id::new())] {
        assert_commits_like(
            &neighbourhood(&(CommitCounter::sample(), color, MeshEffect::sample())),
            |(surface, color, effect)| mesh_commit((*surface, color.as_ref()), effect),
            |(surface, color, effect)| old_mesh_commit((surface, color.as_ref()), effect),
        );
    }
}

#[test]
fn a_crossfades_commit_commits_apart_what_the_text_told_apart() {
    for adapt in [None, Some(OutputAdapt::sample())] {
        assert_commits_like(
            &neighbourhood(&(0.25f32, Map::sample(), 0.75f32, 11u64, adapt)),
            |(t, map, alpha, revision, adapt)| {
                crossfade_commit(*t, map, *alpha, *revision, adapt.as_ref())
            },
            |(t, map, alpha, revision, adapt)| {
                old_commit(
                    format!("{t} {:?} {alpha} {}", map.rows(), revision),
                    adapt.as_ref().map(adapt_key),
                )
            },
        );
    }
}

#[test]
fn an_fx_planes_commit_commits_apart_what_the_text_told_apart() {
    // Its color's id by its `Hash`, as the old one (judgment-log 146.1).
    for color in [None, Some(Id::new())] {
        assert_commits_like(
            &neighbourhood(&(CommitCounter::sample(), Map::sample(), 0.75f32, color)),
            |(surface, map, alpha, color)| plane_commit(*surface, map, *alpha, color.as_ref()),
            |(surface, map, alpha, color)| {
                old_commit(
                    format!("{surface:?} {:?} {alpha}", map.rows()),
                    color.as_ref(),
                )
            },
        );
    }
}

#[test]
fn a_layers_plane_commit_commits_apart_what_the_text_told_apart() {
    assert_commits_like(
        &neighbourhood(&(23u64, Map::sample(), 0.75f32, OutputAdapt::sample())),
        |(revision, map, alpha, adapt)| layer_plane_commit(*revision, map, *alpha, adapt),
        |(revision, map, alpha, adapt)| {
            old_commit(
                format!("{} {:?} {alpha}", revision, map.rows()),
                adapt_key(adapt),
            )
        },
    );
}
