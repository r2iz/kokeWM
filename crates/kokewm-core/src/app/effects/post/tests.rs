// SPDX-License-Identifier: GPL-3.0-or-later
//! The post-processing's commit takes the bits of its warp (judgment-log 146.1): it tells apart
//! exactly what the old text commit did.

use smithay::backend::renderer::utils::CommitCounter;

use super::post_commit;
use crate::elements::commit::oracle::{Moved, assert_commits_like, neighbourhood};
use crate::elements::scene::PostWarp;

/// [`post_commit`] before judgment-log 146.1.
fn old_post_commit(warp: Option<PostWarp>, warped: u64) -> CommitCounter {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    format!("{warp:?}").hash(&mut hasher);
    warped.hash(&mut hasher);
    CommitCounter::from(hasher.finish() as usize)
}

#[test]
fn a_warps_commit_commits_apart_what_the_text_told_apart() {
    let zoom = PostWarp::Zoom {
        center: koke_geom::Point::sample(),
        factor: 2.5,
        nearest: false,
    };
    for warp in [None, Some(PostWarp::sample()), Some(zoom)] {
        assert_commits_like(
            &neighbourhood(&(warp, 9u64)),
            |(warp, warped)| post_commit(*warp, *warped),
            |(warp, warped)| old_post_commit(*warp, *warped),
        );
    }
}
