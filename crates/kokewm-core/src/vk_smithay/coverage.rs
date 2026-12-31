// SPDX-License-Identifier: GPL-3.0-or-later
//! Checks that a frame repairs a scene whose contents are unknown, and chooses the encode
//! damage. Pure.

use koke_geom::{Framebuffer, Rect, Size};
use koke_render::EncodeDamage;
use koke_render::history::{FrameTicket, SceneContents, SceneHistory};
use koke_render::ops::DrawOp;

use super::frame_ops::drawn_rects;

/// The room a frame starts with for what it draws: a few windows' damage.
const DRAWN_RECTS: usize = 64;

/// The scene's side of one frame: begun on the scene's history when the frame starts, it
/// collects what the frame draws and is then checked, which chooses the encode damage.
/// Dropped before its [`CheckedSceneFrame`] is committed, it leaves the scene's contents
/// unknown, so the next frame must redraw all of it.
///
/// `VkFrame::finish` checks first (a frame that does not repair an unknown scene fails
/// before anything is submitted), then submits, then commits the checked frame only if the
/// submission succeeded. Only a checked frame can be committed.
#[derive(Debug)]
pub(crate) struct SceneFrame<'h> {
    history: &'h mut SceneHistory,
    ticket: FrameTicket,
    contents: SceneContents,
    size: Size<i32, Framebuffer>,
    drawn: Vec<Rect<i32, Framebuffer>>,
    whole: bool,
}

impl<'h> SceneFrame<'h> {
    /// Begins a frame on the history of a scene of `size`.
    pub(crate) fn begin(history: &'h mut SceneHistory, size: Size<i32, Framebuffer>) -> Self {
        let (ticket, contents) = history.begin();
        Self {
            history,
            ticket,
            contents,
            size,
            drawn: Vec::with_capacity(DRAWN_RECTS),
            whole: false,
        }
    }

    /// Adds what `op` draws on the scene.
    pub(crate) fn record<T>(&mut self, op: &DrawOp<T>) {
        if self.whole {
            return;
        }
        let w = self.size.w();
        let h = self.size.h();
        for r in drawn_rects(op) {
            if w > 0 && h > 0 && r.left() <= 0 && r.top() <= 0 && r.right() >= w && r.bottom() >= h
            {
                self.whole = true;
                self.drawn.clear();
                return;
            }
            self.drawn.push(r);
        }
    }

    /// Ends the drawing: the part of the scene to encode, as [`encode_damage`] decides it for
    /// what was recorded, and the frame ready to be committed. A frame that fails the check is
    /// dropped, so the scene stays unknown.
    pub(crate) fn check(
        self,
    ) -> Result<(EncodeDamage, CheckedSceneFrame<'h>), IncompleteSceneRepair> {
        let encode = if self.whole {
            EncodeDamage::Full
        } else {
            encode_damage(self.drawn, self.size, self.contents)?
        };
        Ok((
            encode,
            CheckedSceneFrame {
                history: self.history,
                ticket: self.ticket,
            },
        ))
    }
}

/// A [`SceneFrame`] that passed the coverage check. Dropped without
/// [`commit`](Self::commit) (the submission failed), it leaves the scene's contents unknown.
#[derive(Debug)]
pub(crate) struct CheckedSceneFrame<'h> {
    history: &'h mut SceneHistory,
    ticket: FrameTicket,
}

impl CheckedSceneFrame<'_> {
    /// Records that the frame was submitted: the scene now holds it.
    pub(crate) fn commit(self) {
        self.history.commit_drawn(self.ticket);
    }
}

/// The scene's contents are unknown and the drawn rectangles do not cover it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the frame does not repair a scene whose contents are unknown")]
pub(crate) struct IncompleteSceneRepair;

/// The encode damage of a frame that drew `drawn` on a scene of `size`: Full if `drawn`
/// covers the scene, otherwise the union of `drawn` within the scene as disjoint
/// rectangles. An unknown scene must be covered.
fn encode_damage(
    drawn: Vec<Rect<i32, Framebuffer>>,
    size: Size<i32, Framebuffer>,
    contents: SceneContents,
) -> Result<EncodeDamage, IncompleteSceneRepair> {
    let scene = Rect::from_size(size);
    let scene_area = i64::from(scene.width()) * i64::from(scene.height());
    let mut clipped = drawn;
    // Consecutive draws often share damage or paint inside the preceding
    // decoration. Drop contained rectangles before building the sweep events.
    let mut kept = 0;
    for i in 0..clipped.len() {
        let Some(r) = clipped[i].intersection(&scene) else {
            continue;
        };
        if r == scene {
            return Ok(EncodeDamage::Full);
        }
        if kept > 0 {
            let prev = clipped[kept - 1];
            if prev.left() <= r.left()
                && prev.top() <= r.top()
                && prev.right() >= r.right()
                && prev.bottom() >= r.bottom()
            {
                continue;
            }
        }
        clipped[kept] = r;
        kept += 1;
    }
    clipped.truncate(kept);
    if clipped.is_empty() {
        return match contents {
            _ if scene_area == 0 => Ok(EncodeDamage::Full),
            SceneContents::Known => Ok(EncodeDamage::Partial(Vec::new())),
            SceneContents::Unknown => Err(IncompleteSceneRepair),
        };
    }
    if clipped.len() == 1 {
        return match contents {
            SceneContents::Known => Ok(EncodeDamage::Partial(clipped)),
            SceneContents::Unknown => Err(IncompleteSceneRepair),
        };
    }

    // Horizontal-band sweep line with vertical coalescing (Pixman-style): produces a minimal
    // set of pairwise-disjoint rectangles without quadratic fragmentation or per-pair heap
    // allocations.
    clipped.sort_unstable_by_key(Rect::top);
    let mut ys = Vec::with_capacity(clipped.len() * 2);
    for r in &clipped {
        ys.push(r.top());
        ys.push(r.bottom());
    }
    ys.sort_unstable();
    ys.dedup();

    let mut active: Vec<Rect<i32, Framebuffer>> = Vec::with_capacity(clipped.len());
    let mut band_xs: Vec<(i32, i32)> = Vec::with_capacity(clipped.len());
    let mut union: Vec<Rect<i32, Framebuffer>> = Vec::with_capacity(clipped.len());
    let mut covered: i64 = 0;
    let mut cursor = 0;
    let mut prev_band_start = 0;
    let mut prev_band_y1 = i32::MIN;

    for band in ys.windows(2) {
        let (y0, y1) = (band[0], band[1]);
        active.retain(|r| r.bottom() > y0);
        let before_len = active.len();
        while cursor < clipped.len() && clipped[cursor].top() <= y0 {
            if clipped[cursor].bottom() > y0 {
                active.push(clipped[cursor]);
            }
            cursor += 1;
        }
        if active.is_empty() {
            continue;
        }
        if active.len() != before_len {
            active.sort_unstable_by_key(Rect::left);
        }

        band_xs.clear();
        let mut cur_l = active[0].left();
        let mut cur_r = active[0].right();
        for r in &active[1..] {
            if r.left() <= cur_r {
                cur_r = cur_r.max(r.right());
            } else {
                band_xs.push((cur_l, cur_r));
                cur_l = r.left();
                cur_r = r.right();
            }
        }
        band_xs.push((cur_l, cur_r));

        let band_w: i64 = band_xs.iter().map(|&(l, r)| i64::from(r - l)).sum();
        covered += i64::from(y1 - y0) * band_w;

        let can_coalesce = prev_band_y1 == y0
            && union.len() - prev_band_start == band_xs.len()
            && union[prev_band_start..]
                .iter()
                .zip(&band_xs)
                .all(|(r, &(l, rt))| r.left() == l && r.right() == rt);
        if can_coalesce {
            for r in &mut union[prev_band_start..] {
                *r = Rect::from_edges(r.left(), r.top(), r.right(), y1)
                    .expect("coalesced band keeps valid edges");
            }
        } else {
            prev_band_start = union.len();
            for &(l, rt) in &band_xs {
                union
                    .push(Rect::from_edges(l, y0, rt, y1).expect("sweep band has non-empty edges"));
            }
        }
        prev_band_y1 = y1;
    }

    match contents {
        _ if covered == scene_area => Ok(EncodeDamage::Full),
        SceneContents::Known => Ok(EncodeDamage::Partial(union)),
        SceneContents::Unknown => Err(IncompleteSceneRepair),
    }
}

/// [`encode_damage`] of what a test drew.
#[cfg(test)]
pub(crate) fn check(
    drawn: &[Rect<i32, Framebuffer>],
    size: Size<i32, Framebuffer>,
    contents: SceneContents,
) -> Result<EncodeDamage, IncompleteSceneRepair> {
    encode_damage(drawn.to_vec(), size, contents)
}

#[cfg(test)]
mod tests {
    use koke_geom::{Framebuffer, Rect, Size};
    use koke_render::EncodeDamage;
    use koke_render::history::SceneContents;

    use super::{IncompleteSceneRepair, check};

    const W: i32 = 20;
    const H: i32 = 10;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
        Rect::from_edges(l, t, r, b).expect("a valid rectangle")
    }

    fn decoration_damage() -> Vec<Rect<i32, Framebuffer>> {
        let mut drawn = Vec::with_capacity(200);
        for i in 0..100 {
            let x = 100 + i * 7;
            let y = 80 + (i % 20) * 19;
            drawn.push(rect(x, y, x + 220, y + 48));
            drawn.push(rect(x + 12, y + 6, x + 180, y + 32));
        }
        drawn
    }

    #[test]
    fn contained_damage_keeps_the_outer_rect_and_later_extensions() {
        let drawn = [
            rect(-2, 0, 10, 6),
            rect(0, 0, 10, 6),
            rect(2, 1, 3, 4),
            rect(8, 2, 12, 5),
        ];
        assert_disjoint_union(
            check(&drawn, scene(), SceneContents::Known).expect("known scene"),
            &drawn,
        );
    }

    #[test]
    #[ignore = "manual release benchmark"]
    fn benchmark_encode_damage() {
        use std::hint::black_box;
        use std::time::Instant;

        let size = Size::new(1920, 1080).unwrap();
        let busy = decoration_damage();
        let mut full = vec![Rect::from_size(size)];
        full.extend_from_slice(&busy);
        for (name, input) in [
            ("small", &busy[..4]),
            ("decorations", &busy[..]),
            ("full", &full[..]),
            ("repeated", &[busy[0]; 200][..]),
        ] {
            let mut samples = [0; 11];
            for sample in &mut samples {
                let start = Instant::now();
                for _ in 0..5000 {
                    black_box(check(black_box(input), size, SceneContents::Known).unwrap());
                }
                *sample = start.elapsed().as_nanos() / 5000;
            }
            samples.sort_unstable();
            eprintln!("{name}: {} ns/frame", samples[5]);
        }
    }

    fn scene() -> Size<i32, Framebuffer> {
        Size::new(W, H).expect("a valid size")
    }

    /// How many rectangles of `rects` cover each pixel of the scene.
    fn raster(rects: &[Rect<i32, Framebuffer>]) -> Vec<u32> {
        let mut px = vec![0; (W * H) as usize];
        for r in rects {
            for y in r.top().max(0)..r.bottom().min(H) {
                for x in r.left().max(0)..r.right().min(W) {
                    px[(y * W + x) as usize] += 1;
                }
            }
        }
        px
    }

    fn assert_disjoint_union(encode: EncodeDamage, drawn: &[Rect<i32, Framebuffer>]) {
        let EncodeDamage::Partial(rects) = encode else {
            panic!("expected a partial encode, got {encode:?}");
        };
        let full = Rect::from_size(scene());
        assert!(
            rects
                .iter()
                .all(|r| !r.is_empty() && r.intersection(&full) == Some(*r)),
            "{rects:?}"
        );
        let covered: Vec<u32> = raster(drawn).into_iter().map(|n| n.min(1)).collect();
        assert_eq!(raster(&rects), covered, "{rects:?}");
    }

    #[test]
    fn coverage_check() {
        let partial = [rect(0, 0, 10, 6), rect(5, 3, 15, 9), rect(18, 8, 30, 20)];
        let covering = [rect(-5, -5, 12, 20), rect(8, 0, 20, 10)];

        for contents in [SceneContents::Known, SceneContents::Unknown] {
            assert_eq!(check(&covering, scene(), contents), Ok(EncodeDamage::Full));
        }
        assert_disjoint_union(
            check(&partial, scene(), SceneContents::Known).expect("known scenes need no repair"),
            &partial,
        );
        assert_eq!(
            check(&partial, scene(), SceneContents::Unknown),
            Err(IncompleteSceneRepair)
        );
        assert_eq!(
            check(&[], scene(), SceneContents::Known),
            Ok(EncodeDamage::Partial(Vec::new()))
        );
        assert_eq!(
            check(&[], scene(), SceneContents::Unknown),
            Err(IncompleteSceneRepair)
        );
    }

    #[test]
    fn drawing_outside_the_scene_repairs_nothing() {
        let outside = [rect(W, 0, W + 5, H), rect(-5, -5, 0, 0)];

        assert_eq!(
            check(&outside, scene(), SceneContents::Known),
            Ok(EncodeDamage::Partial(Vec::new()))
        );
        assert_eq!(
            check(&outside, scene(), SceneContents::Unknown),
            Err(IncompleteSceneRepair)
        );
    }

    #[test]
    fn overlapping_and_adjacent_rects_coalesce_into_minimal_disjoint_bands() {
        // Horizontal and vertical touching rects forming one solid 12x6 rectangle must
        // coalesce all the way down to 1 rectangle instead of fragmenting into slivers.
        let tiled = [
            rect(2, 1, 6, 4),
            rect(6, 1, 10, 4),
            rect(10, 1, 14, 4),
            rect(2, 4, 8, 7),
            rect(8, 4, 14, 7),
            rect(4, 2, 12, 6),
        ];
        let encode = check(&tiled, scene(), SceneContents::Known).expect("known scene");
        assert_eq!(encode, EncodeDamage::Partial(vec![rect(2, 1, 14, 7)]));

        // Two separated columns stacked vertically coalesce into 2 rectangles, not 4.
        let columns = [
            rect(1, 1, 4, 5),
            rect(10, 1, 15, 5),
            rect(1, 5, 4, 9),
            rect(10, 5, 15, 9),
        ];
        let encode = check(&columns, scene(), SceneContents::Known).expect("known scene");
        assert_disjoint_union(encode.clone(), &columns);
        let EncodeDamage::Partial(rects) = encode else {
            unreachable!();
        };
        assert_eq!(rects.len(), 2, "identical bands coalesce vertically");
    }

    #[test]
    fn many_overlapping_decoration_rects_stay_disjoint_and_bounded() {
        // Simulates a busy frame with 200 overlapping decoration/shadow/text rects in 1920x1080:
        // must produce pairwise-disjoint rects without quadratic sliver explosion.
        let big = Size::new(1920, 1080).expect("valid 1080p size");
        let mut drawn = decoration_damage();
        let EncodeDamage::Partial(rects) =
            check(&drawn, big, SceneContents::Known).expect("known scene")
        else {
            panic!("expected partial coverage");
        };
        assert!(!rects.is_empty());
        // Verify pairwise disjointness and bounded output rect count.
        for (i, a) in rects.iter().enumerate() {
            assert!(!a.is_empty());
            for b in &rects[i + 1..] {
                assert!(
                    a.intersection(b).is_none(),
                    "output rects must be pairwise disjoint: {a:?} vs {b:?}"
                );
            }
        }
        assert!(
            rects.len() <= drawn.len() * 2,
            "coalesced band count should stay linear, got {}",
            rects.len()
        );

        // Full-scene cover short-circuits immediately even with 200 extra overlapping rects.
        drawn.push(rect(0, 0, 1920, 1080));
        assert_eq!(
            check(&drawn, big, SceneContents::Unknown),
            Ok(EncodeDamage::Full)
        );
    }

    #[test]
    fn zero_area_scene_and_vertically_gapped_bands() {
        // Zero-area scene has 0 pixels to repair and is always full.
        let empty = Size::new(0, 0).expect("valid zero size");
        for contents in [SceneContents::Known, SceneContents::Unknown] {
            assert_eq!(check(&[], empty, contents), Ok(EncodeDamage::Full));
            assert_eq!(
                check(&[rect(0, 0, 10, 10)], empty, contents),
                Ok(EncodeDamage::Full)
            );
        }

        // Identical x-intervals separated by an empty vertical gap must NOT coalesce across the gap.
        let gapped = [rect(2, 1, 10, 3), rect(2, 6, 10, 8)];
        let encode = check(&gapped, scene(), SceneContents::Known).expect("known scene");
        assert_disjoint_union(encode.clone(), &gapped);
        assert_eq!(
            encode,
            EncodeDamage::Partial(vec![rect(2, 1, 10, 3), rect(2, 6, 10, 8)]),
            "vertical coalescing must not bridge empty gaps"
        );
    }

    mod scene_frame {
        use koke_geom::{Framebuffer, Rect, Size};
        use koke_render::EncodeDamage;
        use koke_render::history::SceneHistory;
        use koke_render::ops::{DrawOp, Premultiplied};

        use super::super::{IncompleteSceneRepair, SceneFrame};

        fn size() -> Size<i32, Framebuffer> {
            Size::new(8, 4).expect("a valid size")
        }

        fn clear(l: i32, t: i32, r: i32, b: i32) -> DrawOp<()> {
            DrawOp::Clear {
                color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
                at: vec![Rect::from_edges(l, t, r, b).expect("a valid rectangle")],
            }
        }

        /// Draws `ops` in a frame and commits it if it may be encoded.
        fn frame(
            history: &mut SceneHistory,
            ops: &[DrawOp<()>],
        ) -> Result<EncodeDamage, IncompleteSceneRepair> {
            let mut frame = SceneFrame::begin(history, size());
            for op in ops {
                frame.record(op);
            }
            let (encode, checked) = frame.check()?;
            checked.commit();
            Ok(encode)
        }

        #[test]
        fn unknown_scene_needs_a_covering_frame_then_partial_frames_follow() {
            let mut history = SceneHistory::new();
            let half = clear(0, 0, 4, 4);
            let partial = || {
                Ok(EncodeDamage::Partial(vec![
                    Rect::from_edges(0, 0, 4, 4).unwrap(),
                ]))
            };

            assert_eq!(
                frame(&mut history, std::slice::from_ref(&half)),
                Err(IncompleteSceneRepair)
            );
            assert_eq!(
                frame(&mut history, &[half.clone(), clear(4, 0, 8, 4)]),
                Ok(EncodeDamage::Full)
            );
            assert_eq!(frame(&mut history, std::slice::from_ref(&half)), partial());

            history.invalidate();
            assert_eq!(
                frame(&mut history, std::slice::from_ref(&half)),
                Err(IncompleteSceneRepair)
            );
        }

        #[test]
        fn uncommitted_frame_leaves_the_scene_unknown() {
            let mut history = SceneHistory::new();
            let whole = clear(0, 0, 8, 4);
            let half = clear(0, 0, 4, 4);
            let known = |history: &mut SceneHistory| {
                assert_eq!(
                    frame(history, std::slice::from_ref(&whole)),
                    Ok(EncodeDamage::Full)
                );
            };

            known(&mut history);
            let mut unchecked = SceneFrame::begin(&mut history, size());
            unchecked.record(&half);
            drop(unchecked);
            assert_eq!(
                frame(&mut history, std::slice::from_ref(&half)),
                Err(IncompleteSceneRepair),
                "a frame dropped before its check"
            );

            known(&mut history);
            let mut failed_submission = SceneFrame::begin(&mut history, size());
            failed_submission.record(&half);
            let (_, _never_committed) = failed_submission.check().expect("the scene was known");
            assert_eq!(
                frame(&mut history, &[half]),
                Err(IncompleteSceneRepair),
                "a checked frame dropped without commit"
            );
        }
    }

    /// The adapter's path from Smithay's frame calls to the scene history (`frame_ops` →
    /// [`SceneFrame`] → `SceneHistory`), modeled on koke-render's `persistent_scene`: every
    /// submitted frame must present exactly a full redraw and leave a scene that holds it
    /// (the scene is what `SceneContents::Known` promises to later frames), whatever came
    /// before it (dropped frames, failed submissions, invalidations the damage tracker does
    /// or does not see).
    ///
    /// The frame calls are those of Smithay's own `OutputDamageTracker` on the recording
    /// renderer, replayed as the adapter converts them. The tracker clears only the damage
    /// outside opaque elements and culls what opaque elements hide, so the elements' draws
    /// must supply their part of the coverage.
    mod adapter_path {
        use koke_geom::{Framebuffer, Rect, Size};
        use koke_render::EncodeDamage;
        use koke_render::history::SceneHistory;
        use koke_render::ops::DrawOp;
        use proptest::prelude::*;
        use smithay::backend::renderer::damage::OutputDamageTracker;
        use smithay::backend::renderer::element::solid::SolidColorRenderElement;
        use smithay::backend::renderer::element::{Id, Kind};
        use smithay::backend::renderer::utils::CommitCounter;
        use smithay::backend::renderer::{Color32F, TextureFilter};
        use smithay::utils::{Physical, Rectangle, Size as PhysSize, Transform};

        use super::super::SceneFrame;
        use crate::testkit::recording::{RecordingFramebuffer, RecordingRenderer};
        use crate::vk_smithay::frame_ops::{TextureFilters, drawn_rects, replay};

        /// The mode, in the framebuffer's orientation.
        const W: i32 = 12;
        const H: i32 = 8;
        const ELEMENTS: usize = 3;
        const BACKGROUND: u64 = 0;
        const GARBAGE: u64 = u64::MAX;
        const TRANSFORMS: [Transform; 8] = [
            Transform::Normal,
            Transform::_90,
            Transform::_180,
            Transform::_270,
            Transform::Flipped,
            Transform::Flipped90,
            Transform::Flipped180,
            Transform::Flipped270,
        ];

        type PhysRect = Rectangle<i32, Physical>;

        /// A solid color element; a translucent one is drawn over what lies below it.
        #[derive(Debug, Clone, Copy)]
        struct Element {
            rect: PhysRect,
            color: u8,
            opaque: bool,
        }

        impl Element {
            fn smithay_color(&self) -> Color32F {
                let alpha = if self.opaque { 1.0 } else { 0.5 };
                Color32F::new(f32::from(self.color) / 255.0, 0.0, 0.0, alpha)
            }

            fn over(&self, below: u64) -> u64 {
                if self.opaque {
                    u64::from(self.color)
                } else {
                    blend(below, self.color)
                }
            }
        }

        /// The pixel of a translucent `color` over `below`: distinct from every opaque
        /// color and, in practice, from every other stack of colors.
        fn blend(below: u64, color: u8) -> u64 {
            if below == GARBAGE {
                return GARBAGE;
            }
            let mixed = (below ^ 0x9e37_79b9_7f4a_7c15)
                .wrapping_mul(0xbf58_476d_1ce4_e5b9)
                .rotate_left(29)
                ^ u64::from(color);
            (mixed | 1 << 62) & !(1 << 63)
        }

        /// One place in the element stack: its element, if any, and what Smithay's damage
        /// tracker needs to see its changes.
        struct Slot {
            id: Id,
            commit: CommitCounter,
            element: Option<Element>,
        }

        /// The output's contents: a fixed stack of element slots, bottom first, in Physical
        /// coordinates.
        struct Model {
            slots: [Slot; ELEMENTS],
        }

        impl Model {
            fn new() -> Self {
                Self {
                    slots: std::array::from_fn(|_| Slot {
                        id: Id::new(),
                        commit: CommitCounter::default(),
                        element: None,
                    }),
                }
            }

            fn set(&mut self, slot: usize, element: Option<Element>) {
                let slot = &mut self.slots[slot];
                slot.element = element;
                slot.commit.increment();
            }

            fn color_at(&self, x: i32, y: i32) -> u64 {
                self.slots
                    .iter()
                    .filter_map(|s| s.element)
                    .filter(|e| e.rect.contains((x, y)))
                    .fold(BACKGROUND, |below, e| e.over(below))
            }

            /// The elements as the damage tracker takes them: front first.
            fn render_elements(&self) -> Vec<SolidColorRenderElement> {
                self.slots
                    .iter()
                    .rev()
                    .filter_map(|s| {
                        let e = s.element?;
                        Some(SolidColorRenderElement::new(
                            s.id.clone(),
                            e.rect,
                            s.commit,
                            e.smithay_color(),
                            Kind::Unspecified,
                        ))
                    })
                    .collect()
            }
        }

        /// A picture of the framebuffer: one color stack per pixel.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct Canvas(Vec<u64>);

        impl Canvas {
            fn filled(px: u64) -> Self {
                Self(vec![px; (W * H) as usize])
            }

            /// Replaces each pixel of `r` with `px(index, old pixel)`.
            fn fill(&mut self, r: Rect<i32, Framebuffer>, px: impl Fn(usize, u64) -> u64) {
                assert!(
                    r.left() >= 0 && r.top() >= 0 && r.right() <= W && r.bottom() <= H,
                    "{r:?} lies outside the framebuffer"
                );
                for y in r.top()..r.bottom() {
                    for x in r.left()..r.right() {
                        let i = (y * W + x) as usize;
                        self.0[i] = px(i, self.0[i]);
                    }
                }
            }

            fn draw(&mut self, op: &DrawOp<()>) {
                let color = |c: &koke_render::ops::Premultiplied| Element {
                    rect: Rectangle::default(),
                    color: (c.0[0] * 255.0).round() as u8,
                    opaque: c.0[3] >= 1.0,
                };
                match op {
                    DrawOp::Clear { color: c, at } => {
                        let clear = color(c);
                        for r in at {
                            self.fill(*r, |_, _| u64::from(clear.color));
                        }
                    }
                    DrawOp::Solid {
                        dst,
                        damage,
                        color: c,
                    } => {
                        let solid = color(c);
                        for r in damage.iter().filter_map(|d| d.intersection(dst)) {
                            self.fill(r, |_, below| solid.over(below));
                        }
                    }
                    DrawOp::Texture { .. }
                    | DrawOp::TextureYuv { .. }
                    | DrawOp::Backdrop { .. }
                    | DrawOp::Plane { .. }
                    | DrawOp::Crossfade { .. }
                    | DrawOp::Sdf { .. }
                    | DrawOp::Mesh { .. }
                    | DrawOp::User { .. }
                    | DrawOp::Glass { .. }
                    | DrawOp::MeshGlass { .. }
                    | DrawOp::ShadedGlass { .. }
                    | DrawOp::Paint { .. }
                    | DrawOp::Sky { .. }
                    | DrawOp::Pieces { .. }
                    | DrawOp::Blended { .. } => {
                        unreachable!("the model draws no textures, backdrops, planes or shapes")
                    }
                }
            }

            fn encode(&mut self, scene: &Canvas, encode: &EncodeDamage) {
                let rects = match encode {
                    EncodeDamage::Full => vec![Rect::from_size(framebuffer())],
                    EncodeDamage::Partial(rects) => rects.clone(),
                };
                for r in rects {
                    self.fill(r, |i, _| scene.0[i]);
                }
            }
        }

        fn framebuffer() -> Size<i32, Framebuffer> {
            Size::new(W, H).expect("a valid size")
        }

        /// The output redrawn in full, placed on the framebuffer as Smithay's renderers
        /// place Physical pixels.
        fn full_redraw(model: &Model, render: Transform) -> Canvas {
            let physical: PhysSize<i32, Physical> = render.transform_size((W, H).into());
            let mut canvas = Canvas::filled(GARBAGE);
            for y in 0..physical.h {
                for x in 0..physical.w {
                    let at = render
                        .transform_rect_in(Rectangle::new((x, y).into(), (1, 1).into()), &physical);
                    let px = Rect::from_edges(at.loc.x, at.loc.y, at.loc.x + 1, at.loc.y + 1)
                        .expect("a valid rectangle");
                    canvas.fill(px, |_, _| model.color_at(x, y));
                }
            }
            canvas
        }

        /// What happens to a frame that has something to draw.
        #[derive(Debug, Clone, Copy)]
        enum Outcome {
            /// Finished and submitted.
            Submitted,
            /// Dropped before `finish` (a draw call failed): nothing is submitted.
            Dropped,
            /// `finish` passes the coverage check, but the submission fails and leaves
            /// garbage in the drawn part of the scene and the encoded part of the target.
            SubmitFailed,
        }

        /// An invalidation of the scene before a frame.
        #[derive(Debug, Clone, Copy)]
        enum Invalidation {
            /// The app also resets the damage tracker, so the next frame is full.
            WithTracker,
            /// The damage tracker keeps its state and may draw only the damage.
            SceneOnly,
        }

        #[derive(Debug, Clone)]
        struct Step {
            changes: Vec<(usize, Option<Element>)>,
            invalidation: Option<Invalidation>,
            outcome: Outcome,
        }

        fn element() -> impl Strategy<Value = Element> {
            (
                -4..W,
                -4..W,
                0..8i32,
                0..8i32,
                1u8..200,
                prop::bool::weighted(0.7),
            )
                .prop_map(|(x, y, w, h, color, opaque)| Element {
                    rect: Rectangle::new((x, y).into(), (w, h).into()),
                    color,
                    opaque,
                })
        }

        fn step() -> impl Strategy<Value = Step> {
            (
                prop::collection::vec((0..ELEMENTS, prop::option::of(element())), 0..3),
                prop_oneof![
                    8 => Just(None),
                    1 => Just(Some(Invalidation::WithTracker)),
                    1 => Just(Some(Invalidation::SceneOnly)),
                ],
                prop_oneof![
                    6 => Just(Outcome::Submitted),
                    1 => Just(Outcome::Dropped),
                    1 => Just(Outcome::SubmitFailed),
                ],
            )
                .prop_map(|(changes, invalidation, outcome)| Step {
                    changes,
                    invalidation,
                    outcome,
                })
        }

        fn run(render: Transform, steps: Vec<Step>) -> Result<(), TestCaseError> {
            // The damage tracker takes the wl_output transform and renders with its inverse.
            let new_tracker = || OutputDamageTracker::new((W, H), 1.0, render.invert());
            let mut tracker = new_tracker();
            // Whether the tracker has no state, so its next frame redraws the whole output.
            // Smithay forgets its state after any error, so a failed frame resets it.
            let mut tracker_reset = true;
            let mut renderer = RecordingRenderer::new();
            let mut target_buffer = RecordingFramebuffer::new((W, H).into());
            let mut model = Model::new();
            let mut history = SceneHistory::new();
            let mut scene = Canvas::filled(GARBAGE);
            let mut target = Canvas::filled(GARBAGE);
            // Whether the scene holds the last submitted frame.
            let mut scene_known = false;

            for step in steps {
                for (slot, element) in step.changes {
                    model.set(slot, element);
                }
                if let Some(invalidation) = step.invalidation {
                    history.invalidate();
                    scene = Canvas::filled(GARBAGE);
                    scene_known = false;
                    if matches!(invalidation, Invalidation::WithTracker) {
                        tracker = new_tracker();
                        tracker_reset = true;
                    }
                }

                // The target is the same buffer every frame: age 1.
                tracker
                    .render_output(
                        &mut renderer,
                        &mut target_buffer,
                        1,
                        &model.render_elements(),
                        Color32F::BLACK,
                    )
                    .expect("the recording renderer does not fail");
                let Some(recorded) = renderer.take_frames().pop() else {
                    // Nothing was damaged: the tracker started no frame.
                    continue;
                };
                let ops: Vec<DrawOp<()>> = replay(
                    &recorded,
                    TextureFilters {
                        upscale: TextureFilter::Nearest,
                        downscale: TextureFilter::Nearest,
                    },
                    |_| unreachable!("the model draws no textures"),
                );

                let mut frame = SceneFrame::begin(&mut history, framebuffer());
                for op in &ops {
                    frame.record(op);
                }
                if matches!(step.outcome, Outcome::Dropped) {
                    drop(frame);
                    scene_known = false;
                    tracker = new_tracker();
                    tracker_reset = true;
                    continue;
                }
                let Ok((encode, checked)) = frame.check() else {
                    prop_assert!(
                        !tracker_reset && !scene_known,
                        "only a partial frame on an unknown scene fails"
                    );
                    tracker = new_tracker();
                    tracker_reset = true;
                    continue;
                };
                if tracker_reset {
                    prop_assert_eq!(&encode, &EncodeDamage::Full);
                }
                match step.outcome {
                    Outcome::Dropped => unreachable!("handled before the check"),
                    Outcome::SubmitFailed => {
                        for r in ops.iter().flat_map(drawn_rects) {
                            scene.fill(r, |_, _| GARBAGE);
                        }
                        // `checked` is not committed.
                        target.encode(&Canvas::filled(GARBAGE), &encode);
                        scene_known = false;
                        tracker = new_tracker();
                        tracker_reset = true;
                    }
                    Outcome::Submitted => {
                        for op in &ops {
                            scene.draw(op);
                        }
                        target.encode(&scene, &encode);
                        checked.commit();
                        let full = full_redraw(&model, render);
                        prop_assert_eq!(&target, &full, "the presented frame");
                        prop_assert_eq!(&scene, &full, "a committed scene is complete");
                        scene_known = true;
                        tracker_reset = false;
                    }
                }
            }
            Ok(())
        }

        proptest! {
            #[test]
            fn adapter_scene_repair_matches_full_redraw(
                render in prop::sample::select(TRANSFORMS.to_vec()),
                steps in prop::collection::vec(step(), 1..40),
            ) {
                run(render, steps)?;
            }
        }
    }

    /// A full frame of a surface with a notched opaque region at a fractional scale repairs
    /// an unknown scene: Smithay's opaque regions reach past the element, and only the
    /// clipped ones of `elements::scene` leave no pixel undrawn.
    mod fractional_surface {
        use koke_geom::{Framebuffer, OutputFrame, Point, Scale120, Size, Transform};
        use koke_render::EncodeDamage;
        use koke_render::history::SceneHistory;
        use smithay::backend::renderer::damage::OutputDamageTracker;
        use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
        use smithay::backend::renderer::element::{AsRenderElements, RenderElement};
        use smithay::backend::renderer::{Color32F, TextureFilter};
        use smithay::desktop::Window;
        use smithay::utils::Transform as SmithayTransform;

        use super::super::{IncompleteSceneRepair, SceneFrame};
        use crate::elements::scene::{SceneSnapshot, SceneWindow, surface_elements};
        use crate::testkit::client::ShmContents;
        use crate::testkit::fixture::Fixture;
        use crate::testkit::recording::{RecordingFramebuffer, RecordingRenderer};
        use crate::vk_smithay::frame_ops::{TextureFilters, replay};

        const W: i32 = 120;
        const H: i32 = 90;
        const WIRE: u32 = 180;

        /// Draws `elements` in full (age 0) and checks the frame on an unknown scene.
        fn repair<E: RenderElement<RecordingRenderer>>(
            renderer: &mut RecordingRenderer,
            elements: &[E],
        ) -> Result<EncodeDamage, IncompleteSceneRepair> {
            let mut tracker = OutputDamageTracker::new((W, H), 1.5, SmithayTransform::Normal);
            tracker
                .render_output(
                    renderer,
                    &mut RecordingFramebuffer::new((W, H).into()),
                    0,
                    elements,
                    Color32F::BLACK,
                )
                .expect("the recording renderer does not fail");
            let recorded = renderer.take_frames().pop().expect("a full frame");
            let filters = TextureFilters {
                upscale: TextureFilter::Nearest,
                downscale: TextureFilter::Nearest,
            };
            let mut history = SceneHistory::new();
            let size: Size<i32, Framebuffer> = Size::new(W, H).expect("a valid size");
            let mut frame = SceneFrame::begin(&mut history, size);
            for op in &replay(&recorded, filters, |_| ()) {
                frame.record(op);
            }
            frame.check().map(|(encode, _)| encode)
        }

        #[test]
        fn notched_opaque_surface_repairs_an_unknown_scene() {
            let mut fixture = Fixture::new().expect("a fixture");
            let mut client = fixture.connect().expect("a client");
            fixture
                .map_toplevel_with(&mut client, ShmContents::Zero, |c, t| {
                    c.set_opaque_region(t, [0, 0, 64, 48], &[[0, 0, 3, 3]])
                })
                .expect("a mapped toplevel");
            let window: Window = fixture
                .state()
                .windows()
                .iter()
                .map(|(_, record)| record.window().clone())
                .next()
                .expect("one window");
            let out = OutputFrame::new(
                Point::new(0, 0),
                Size::new(W, H).expect("a valid size"),
                Scale120::from_wire(WIRE).expect("a valid scale"),
                Transform::Normal,
            )
            .expect("a valid output frame");
            let scene = SceneSnapshot {
                windows: vec![SceneWindow {
                    window: window.clone(),
                    loc: Point::new(0.0, 0.0),
                    decoration: None,
                    visual: None,
                    layer: None,
                    crossfade: None,
                }],
                ..SceneSnapshot::default()
            };
            let mut renderer = RecordingRenderer::new();

            let clipped = surface_elements(
                &mut renderer,
                &scene,
                &out,
                &crate::elements::color::SceneColor::default(),
            )
            .elements;
            let unclipped = window.render_elements::<WaylandSurfaceRenderElement<_>>(
                &mut renderer,
                (0, 0).into(),
                1.5.into(),
                1.0,
            );

            assert_eq!(repair(&mut renderer, &clipped), Ok(EncodeDamage::Full));
            assert_eq!(
                repair(&mut renderer, &unclipped),
                Err(IncompleteSceneRepair),
                "Smithay's own regions leave pixels undrawn"
            );
        }
    }

    /// Smithay's stand-in of a client buffer on an overlay plane (`OverlayPlaneElement`,
    /// exported and made to clear what it claims by kokeWM's Smithay patch 17;
    /// judgment-log 143.3) repairs an unknown scene: in a full frame each stand-in clears to
    /// transparent black exactly the damage within its opaque regions (not its bounding box,
    /// where a translucent element behind it shows), and in a later partial frame only where
    /// that frame's damage meets them; under every output transform.
    mod overlay_stand_in {
        use koke_geom::{Framebuffer, Size};
        use koke_render::EncodeDamage;
        use koke_render::history::SceneHistory;
        use smithay::backend::drm::compositor::OverlayPlaneElement;
        use smithay::backend::renderer::damage::OutputDamageTracker;
        use smithay::backend::renderer::element::solid::SolidColorRenderElement;
        use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement};
        use smithay::backend::renderer::utils::{CommitCounter, OpaqueRegions};
        use smithay::backend::renderer::{Color32F, Renderer, TextureFilter};
        use smithay::render_elements;
        use smithay::utils::user_data::UserDataMap;
        use smithay::utils::{Buffer, Physical, Rectangle, Scale, Transform};

        use super::super::{IncompleteSceneRepair, SceneFrame};
        use crate::testkit::recording::{
            RecordedFrame, RecordedOp, RecordingFramebuffer, RecordingRenderer,
        };
        use crate::vk_smithay::frame_ops::{TextureFilters, replay};

        /// The mode: square, so that every transform keeps the elements on the output.
        const SIDE: i32 = 96;
        const TRANSFORMS: [Transform; 8] = [
            Transform::Normal,
            Transform::_90,
            Transform::_180,
            Transform::_270,
            Transform::Flipped,
            Transform::Flipped90,
            Transform::Flipped180,
            Transform::Flipped270,
        ];

        type PhysRect = Rectangle<i32, Physical>;

        fn rect(x: i32, y: i32, w: i32, h: i32) -> PhysRect {
            Rectangle::new((x, y).into(), (w, h).into())
        }

        /// A client surface's element on an overlay plane: `geometry`, opaque where `opaque`
        /// says (relative to it). Only its stand-in is drawn.
        struct OnOverlay {
            id: Id,
            geometry: PhysRect,
            opaque: Vec<PhysRect>,
        }

        impl Element for OnOverlay {
            fn id(&self) -> &Id {
                &self.id
            }

            fn current_commit(&self) -> CommitCounter {
                CommitCounter::default()
            }

            fn src(&self) -> Rectangle<f64, Buffer> {
                Rectangle::from_size(
                    (
                        f64::from(self.geometry.size.w),
                        f64::from(self.geometry.size.h),
                    )
                        .into(),
                )
            }

            fn geometry(&self, _scale: Scale<f64>) -> PhysRect {
                self.geometry
            }

            fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
                OpaqueRegions::from_slice(&self.opaque)
            }
        }

        impl<R: Renderer> RenderElement<R> for OnOverlay {
            fn draw(
                &self,
                _frame: &mut R::Frame<'_, '_>,
                _src: Rectangle<f64, Buffer>,
                _dst: PhysRect,
                _damage: &[PhysRect],
                _opaque_regions: &[PhysRect],
                _cache: Option<&UserDataMap>,
            ) -> Result<(), R::Error> {
                unreachable!("an overlay plane shows it: only its stand-in is drawn")
            }
        }

        render_elements! {
            Drawn<'a, R, E>;
            StandIn=OverlayPlaneElement,
            Other=&'a E,
        }

        /// The output's elements, front to back: the stand-ins of an XRGB video (opaque in
        /// full) and of a window opaque in an L (its bounding box's corner translucent), a
        /// translucent element under that corner, a spot partly under the video (of a
        /// commit the test moves) and the background.
        struct Scene {
            video: OnOverlay,
            notched: OnOverlay,
            ids: [Id; 2],
            translucent: Id,
            spot: Id,
            background: Id,
        }

        impl Scene {
            fn new() -> Self {
                Self {
                    video: OnOverlay {
                        id: Id::new(),
                        geometry: rect(16, 12, 32, 24),
                        opaque: vec![rect(0, 0, 32, 24)],
                    },
                    notched: OnOverlay {
                        id: Id::new(),
                        geometry: rect(52, 50, 40, 30),
                        opaque: vec![rect(0, 0, 40, 10), rect(0, 10, 10, 20)],
                    },
                    ids: [Id::new(), Id::new()],
                    translucent: Id::new(),
                    spot: Id::new(),
                    background: Id::new(),
                }
            }

            /// The stand-ins, as `render_frame` makes them.
            fn stand_ins(&self) -> [OverlayPlaneElement; 2] {
                let stand_in = |id: &Id, element: &OnOverlay| {
                    OverlayPlaneElement::from_render_element::<RecordingRenderer, _>(
                        id.clone(),
                        element,
                        1.0,
                    )
                    .expect("opaque regions")
                };
                [
                    stand_in(&self.ids[0], &self.video),
                    stand_in(&self.ids[1], &self.notched),
                ]
            }

            /// The elements the renderer draws, front to back.
            fn solids(&self, spot_commit: usize) -> [SolidColorRenderElement; 3] {
                let solid = |id: &Id, at: PhysRect, commit: usize, color: Color32F| {
                    let mut counter = CommitCounter::default();
                    for _ in 0..commit {
                        counter.increment();
                    }
                    SolidColorRenderElement::new(id.clone(), at, counter, color, Kind::Unspecified)
                };
                [
                    solid(
                        &self.translucent,
                        rect(58, 56, 30, 20),
                        0,
                        Color32F::new(0.0, 0.0, 0.5, 0.5),
                    ),
                    solid(
                        &self.spot,
                        rect(40, 20, 20, 10),
                        spot_commit,
                        Color32F::new(0.5, 0.0, 0.0, 1.0),
                    ),
                    solid(
                        &self.background,
                        rect(0, 0, SIDE, SIDE),
                        0,
                        Color32F::new(0.2, 0.2, 0.2, 1.0),
                    ),
                ]
            }

            /// What the stand-ins claim, on the output.
            fn claimed(&self) -> Vec<PhysRect> {
                [&self.video, &self.notched]
                    .into_iter()
                    .flat_map(|e| {
                        e.opaque
                            .iter()
                            .map(|r| Rectangle::new(r.loc + e.geometry.loc, r.size))
                    })
                    .collect()
            }
        }

        /// The pixels of the output `rects` cover.
        fn raster(rects: &[PhysRect]) -> Vec<bool> {
            let mut px = vec![false; usize::try_from(SIDE * SIDE).expect("small")];
            for r in rects {
                for y in r.loc.y..r.loc.y + r.size.h {
                    for x in r.loc.x..r.loc.x + r.size.w {
                        px[usize::try_from(y * SIDE + x).expect("on the output")] = true;
                    }
                }
            }
            px
        }

        /// The areas the frame cleared to transparent black: only the stand-ins do.
        fn cleared(frame: &RecordedFrame) -> Vec<PhysRect> {
            frame
                .ops
                .iter()
                .flat_map(|op| match op {
                    RecordedOp::Clear { color, at } if *color == Color32F::TRANSPARENT => {
                        at.clone()
                    }
                    _ => Vec::new(),
                })
                .collect()
        }

        /// The stand-ins in front of the solids, as `render_frame` chains them.
        fn primary<'a>(
            stand_ins: [OverlayPlaneElement; 2],
            solids: &'a [SolidColorRenderElement],
        ) -> Vec<Drawn<'a, RecordingRenderer, SolidColorRenderElement>> {
            stand_ins
                .into_iter()
                .map(Drawn::StandIn)
                .chain(solids.iter().map(Drawn::Other))
                .collect()
        }

        /// The coverage check of `frame` on `history`.
        fn check(
            history: &mut SceneHistory,
            frame: &RecordedFrame,
        ) -> Result<EncodeDamage, IncompleteSceneRepair> {
            let filters = TextureFilters {
                upscale: TextureFilter::Nearest,
                downscale: TextureFilter::Nearest,
            };
            let size: Size<i32, Framebuffer> = Size::new(SIDE, SIDE).expect("a valid size");
            let mut scene = SceneFrame::begin(history, size);
            for op in &replay(frame, filters, |_| ()) {
                scene.record(op);
            }
            scene.check().map(|(encode, checked)| {
                checked.commit();
                encode
            })
        }

        #[test]
        fn a_stand_in_clears_what_it_claims_and_the_frame_repairs_an_unknown_scene() {
            for render in TRANSFORMS {
                let scene = Scene::new();
                let mut tracker = OutputDamageTracker::new((SIDE, SIDE), 1.0, render.invert());
                let mut renderer = RecordingRenderer::new();
                let mut target = RecordingFramebuffer::new((SIDE, SIDE).into());
                let mut history = SceneHistory::new();

                let solids = scene.solids(0);
                let elements = primary(scene.stand_ins(), &solids);
                tracker
                    .render_output(&mut renderer, &mut target, 0, &elements, Color32F::BLACK)
                    .expect("the recording renderer does not fail");
                let full = renderer.take_frames().pop().expect("a full frame");
                assert_eq!(
                    check(&mut history, &full),
                    Ok(EncodeDamage::Full),
                    "{render:?}: the full frame repairs the unknown scene"
                );
                assert_eq!(
                    raster(&cleared(&full)),
                    raster(&scene.claimed()),
                    "{render:?}: exactly what the stand-ins claim is cleared"
                );

                let solids = scene.solids(1);
                let elements = primary(scene.stand_ins(), &solids);
                tracker
                    .render_output(&mut renderer, &mut target, 1, &elements, Color32F::BLACK)
                    .expect("the recording renderer does not fail");
                let partial = renderer.take_frames().pop().expect("the spot's frame");
                assert!(
                    matches!(check(&mut history, &partial), Ok(EncodeDamage::Partial(_))),
                    "{render:?}: a partial frame on the known scene"
                );
                assert_eq!(
                    raster(&cleared(&partial)),
                    raster(&[rect(40, 20, 8, 10)]),
                    "{render:?}: only the spot's damage within the video's stand-in"
                );
            }
        }
    }
}
