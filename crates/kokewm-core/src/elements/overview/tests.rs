// SPDX-License-Identifier: GPL-3.0-or-later
//! A thumbnail plane's commit takes the bits of what it draws (judgment-log 146.1): it tells
//! apart exactly what the old text commit did.

use koke_color::OutputAdapt;
use koke_geom::{Homography, OutputPhysical};
use smithay::backend::renderer::utils::CommitCounter;

use super::plane_commit;
use crate::elements::color::adapt_key;
use crate::elements::commit::oracle::{Moved, assert_commits_like, neighbourhood};

/// The text hash from before judgment-log 146.1, using the full projective map.
fn old_plane_commit(
    revision: u64,
    map: &Homography<OutputPhysical, OutputPhysical>,
    tint: [f32; 4],
    adapt: Option<OutputAdapt>,
) -> CommitCounter {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    format!("{revision} {:?} {tint:?}", map.rows()).hash(&mut hasher);
    adapt.as_ref().map(adapt_key).hash(&mut hasher);
    CommitCounter::from(hasher.finish() as usize)
}

#[test]
fn a_thumbnails_plane_commits_apart_what_the_text_told_apart() {
    for adapt in [None, Some(OutputAdapt::sample())] {
        let inputs = neighbourhood(&(
            17u64,
            Homography::<OutputPhysical, OutputPhysical>::sample(),
            [0.5f32, 0.25, 0.75, 1.0],
            adapt,
        ));
        assert_commits_like(
            &inputs,
            |(revision, map, tint, adapt)| plane_commit(*revision, map, *tint, *adapt),
            |(revision, map, tint, adapt)| old_plane_commit(*revision, map, *tint, *adapt),
        );
    }
}
