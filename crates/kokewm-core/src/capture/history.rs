// SPDX-License-Identifier: GPL-3.0-or-later
//! What changed in a scene since a capture last took it (ADR-010 decision 9).
//!
//! A scene's history counts the frames drawn on it and keeps what each changed. A capture
//! remembers the [`ScenePoint`] its last frame showed, and its next frame encodes what
//! changed since ([`CaptureHistory::since`]): all of the scene for its first frame, for a
//! point of another scene (one made after a resize or a device rebuild) and across a frame
//! that redrew the whole scene. The history keeps every frame, its oldest frames merged
//! (their damage together, at most [`MAX_RECTS`] rectangles or their bounding box), so the
//! damage since an old point is never smaller than what changed.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

use koke_geom::{Framebuffer, Rect};
use koke_render::EncodeDamage;

/// How many entries a history keeps before it merges its oldest two.
const DEPTH: usize = 16;
/// How many rectangles a merged entry keeps before it becomes their bounding box.
const MAX_RECTS: usize = 32;

/// The scenes made so far (each history is one scene's).
static SCENES: AtomicU64 = AtomicU64::new(0);

/// A moment of a scene: the scene, and how many frames were drawn on it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScenePoint {
    scene: u64,
    frame: u64,
}

/// The history of one scene, from its first frame.
#[derive(Debug)]
pub(crate) struct CaptureHistory {
    scene: u64,
    frame: u64,
    /// Oldest first: the frames `first..=last` and what they changed together.
    entries: VecDeque<Entry>,
}

#[derive(Debug)]
struct Entry {
    first: u64,
    last: u64,
    damage: EncodeDamage,
}

impl CaptureHistory {
    /// The history of a new scene, on which nothing was drawn yet.
    pub(crate) fn new() -> Self {
        Self {
            scene: SCENES.fetch_add(1, Ordering::Relaxed),
            frame: 0,
            entries: VecDeque::new(),
        }
    }

    /// The scene as it is now.
    pub(crate) fn now(&self) -> ScenePoint {
        ScenePoint {
            scene: self.scene,
            frame: self.frame,
        }
    }

    /// A frame was drawn on the scene, changing `damage`.
    pub(crate) fn push(&mut self, damage: EncodeDamage) {
        self.frame += 1;
        self.entries.push_back(Entry {
            first: self.frame,
            last: self.frame,
            damage,
        });
        if self.entries.len() > DEPTH {
            let older = self.entries.pop_front().expect("more than DEPTH entries");
            let newer = self.entries.front_mut().expect("more than DEPTH entries");
            // A whole frame is not merged but dropped: the points before what the history
            // keeps get the whole scene anyway.
            if let (EncodeDamage::Partial(damage), EncodeDamage::Partial(rects)) =
                (older.damage, &mut newer.damage)
            {
                *rects = merge(damage, std::mem::take(rects));
                newer.first = older.first;
            }
        }
    }

    /// What changed in the scene since `point` (`None`: a capture's first frame): all of it
    /// for `None`, a point of another scene, or a frame that redrew it whole since;
    /// otherwise the rectangles the frames since changed (possibly overlapping; none if
    /// nothing changed).
    pub(crate) fn since(&self, point: Option<ScenePoint>) -> EncodeDamage {
        let kept = self.entries.front().map_or(self.frame, |e| e.first - 1);
        let Some(point) =
            point.filter(|p| p.scene == self.scene && kept <= p.frame && p.frame <= self.frame)
        else {
            return EncodeDamage::Full;
        };
        let mut rects = Vec::new();
        for entry in self.entries.iter().filter(|e| e.last > point.frame) {
            match &entry.damage {
                EncodeDamage::Full => return EncodeDamage::Full,
                EncodeDamage::Partial(damage) => rects.extend_from_slice(damage),
            }
        }
        EncodeDamage::Partial(rects)
    }
}

/// `older` and `newer` together, as at most [`MAX_RECTS`] rectangles.
fn merge(
    mut older: Vec<Rect<i32, Framebuffer>>,
    newer: Vec<Rect<i32, Framebuffer>>,
) -> Vec<Rect<i32, Framebuffer>> {
    older.extend(newer);
    if older.len() > MAX_RECTS {
        older = bounding_box(&older).into_iter().collect();
    }
    older
}

/// The smallest rectangle around `rects`; `None` for none.
pub(crate) fn bounding_box(rects: &[Rect<i32, Framebuffer>]) -> Option<Rect<i32, Framebuffer>> {
    let first = rects.first()?;
    let (mut l, mut t, mut r, mut b) = (first.left(), first.top(), first.right(), first.bottom());
    for rect in &rects[1..] {
        l = l.min(rect.left());
        t = t.min(rect.top());
        r = r.max(rect.right());
        b = b.max(rect.bottom());
    }
    Rect::from_edges(l, t, r, b).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
        Rect::from_edges(l, t, r, b).expect("a valid rectangle")
    }

    fn partial(rects: &[Rect<i32, Framebuffer>]) -> EncodeDamage {
        EncodeDamage::Partial(rects.to_vec())
    }

    /// Every pixel of `inner` is in `outer` (both partial), on a 200x200 grid.
    fn covers(outer: &EncodeDamage, inner: &[Rect<i32, Framebuffer>]) -> bool {
        let EncodeDamage::Partial(outer) = outer else {
            return true;
        };
        inner.iter().all(|r| {
            (r.top()..r.bottom()).all(|y| {
                (r.left()..r.right()).all(|x| {
                    outer
                        .iter()
                        .any(|o| o.left() <= x && x < o.right() && o.top() <= y && y < o.bottom())
                })
            })
        })
    }

    #[test]
    fn a_first_frame_and_a_point_of_another_scene_take_all_of_it() {
        let mut history = CaptureHistory::new();
        let other = CaptureHistory::new();
        history.push(partial(&[rect(0, 0, 4, 4)]));
        assert_eq!(history.since(None), EncodeDamage::Full);
        assert_eq!(history.since(Some(other.now())), EncodeDamage::Full);
        assert_ne!(history.now(), other.now(), "two scenes, two points");
    }

    #[test]
    fn the_damage_since_a_point_is_what_the_frames_since_changed() {
        let mut history = CaptureHistory::new();
        history.push(EncodeDamage::Full);
        let start = history.now();
        assert_eq!(history.since(Some(start)), partial(&[]), "nothing since");
        history.push(partial(&[rect(0, 0, 4, 4)]));
        let middle = history.now();
        history.push(partial(&[rect(10, 10, 12, 12)]));
        assert_eq!(
            history.since(Some(start)),
            partial(&[rect(0, 0, 4, 4), rect(10, 10, 12, 12)])
        );
        assert_eq!(
            history.since(Some(middle)),
            partial(&[rect(10, 10, 12, 12)])
        );
        history.push(EncodeDamage::Full);
        assert_eq!(
            history.since(Some(middle)),
            EncodeDamage::Full,
            "a whole frame since"
        );
        let end = history.now();
        history.push(partial(&[]));
        assert_eq!(
            history.since(Some(end)),
            partial(&[]),
            "a frame that changed nothing"
        );
    }

    #[test]
    fn an_old_point_gets_at_least_what_changed_since_however_many_frames() {
        let mut history = CaptureHistory::new();
        let before = history.now();
        history.push(EncodeDamage::Full);
        let start = history.now();
        let mut drawn = Vec::new();
        let mut points = Vec::new();
        for i in 0..200 {
            let r = rect(i % 190, (i * 7) % 190, i % 190 + 3, (i * 7) % 190 + 2);
            history.push(partial(&[r]));
            drawn.push(r);
            points.push(history.now());
        }
        assert_eq!(
            history.since(Some(before)),
            EncodeDamage::Full,
            "across the whole frame, dropped from the history"
        );
        let since = history.since(Some(start));
        assert!(covers(&since, &drawn), "everything since the start");
        let EncodeDamage::Partial(rects) = &since else {
            panic!("no whole frame since the start: {since:?}");
        };
        assert!(rects.len() <= DEPTH * MAX_RECTS, "bounded: {}", rects.len());
        // A recent point gets only the recent frames, exactly.
        let recent = points[195];
        assert_eq!(history.since(Some(recent)), partial(&drawn[196..]));
    }

    #[test]
    fn the_bounding_box_holds_every_rectangle() {
        assert_eq!(bounding_box(&[]), None);
        assert_eq!(
            bounding_box(&[rect(5, 6, 7, 8), rect(-1, 2, 3, 4), rect(0, 0, 1, 10)]),
            Some(rect(-1, 0, 7, 10))
        );
    }
}
