// SPDX-License-Identifier: GPL-3.0-or-later
//! The cursor plane's fallback (m5a-plan P1, 3 の 12, 4.4): Smithay assigns the cursor plane
//! before it renders the primary plane, and renders on the primary plane, in the same frame,
//! a cursor that the plane refuses; kokeWM's cursor draws itself into the cursor tile only
//! when the primary plane renders it (m3-plan C0). Over the fake chain, whose cursor plane
//! takes the cursor or is made to refuse it, with the recording renderer: in every frame the
//! cursor shows exactly once, on the plane or in the buffer on screen, at its place, and the
//! frame's outcome says where (L2).

use std::collections::BTreeSet;

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::utils::OpaqueRegions;
use smithay::backend::renderer::{Color32F, Frame as _};
use smithay::output::Output;
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer as BufferCoords, Physical, Rectangle, Scale};

use super::{BLUE, Chain, H, RED, W, chain, output};
use crate::elements::cursor::CursorOps;
use crate::elements::effect::EffectRenderer;
use crate::output::drm::DrmPresenter;
use crate::output::{CursorOutcome, NotTakenAt, OutputPresenter, PlaneFlags, PresentOutcome};
use crate::testkit::fake_scanout::{FakePlanes, PlaneRefusal};
use crate::testkit::recording::{RecordedOp, RecordingError, RecordingFrame, RecordingRenderer};
use crate::testkit::tty_journal::TtyJournal;

const WHITE: Color32F = Color32F::new(1.0, 1.0, 1.0, 1.0);
const GREY: Color32F = Color32F::new(0.5, 0.5, 0.5, 1.0);
/// The frames want the cursor plane, as C1's do while the cursor fits it.
const CURSOR_PLANE: PlaneFlags = PlaneFlags {
    cursor: true,
    ..PlaneFlags::COMPOSITE
};

/// What the fake's cursor plane does with the cursor in a frame.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum CursorPlane {
    Takes,
    /// It fails to take it (at its TEST_ONLY commit).
    Refuses,
}

type Rect = Rectangle<i32, Physical>;

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rectangle::new((x, y).into(), (w, h).into())
}

/// A part of the test's scene: an opaque solid, or a cursor offered to the cursor plane
/// (`Kind::Cursor`, as C1's cursor that wants the plane) that draws itself as kokeWM's
/// `CursorElement` does: whole, between `begin_cursor` and `end_cursor`, whenever the
/// primary plane renders it.
#[derive(Debug)]
struct Part {
    id: Id,
    commit: CommitCounter,
    geometry: Rect,
    color: Color32F,
    cursor: bool,
}

impl Part {
    fn solid(geometry: Rect, color: Color32F) -> Self {
        Self {
            id: Id::new(),
            commit: CommitCounter::default(),
            geometry,
            color,
            cursor: false,
        }
    }

    fn cursor(geometry: Rect) -> Self {
        Self {
            color: WHITE,
            cursor: true,
            ..Self::solid(geometry, WHITE)
        }
    }

    fn recolor(&mut self) {
        self.color = if self.color == RED { BLUE } else { RED };
        self.commit.increment();
    }

    /// The element of this frame: the part as it is now.
    fn element(&self) -> Self {
        Self {
            id: self.id.clone(),
            ..*self
        }
    }
}

impl Element for Part {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        Rectangle::from_size(
            (
                f64::from(self.geometry.size.w),
                f64::from(self.geometry.size.h),
            )
                .into(),
        )
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rect {
        self.geometry
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        if self.cursor {
            OpaqueRegions::default()
        } else {
            OpaqueRegions::from_slice(&[Rectangle::from_size(self.geometry.size)])
        }
    }

    fn kind(&self) -> Kind {
        if self.cursor {
            Kind::Cursor
        } else {
            Kind::Unspecified
        }
    }
}

impl RenderElement<RecordingRenderer> for Part {
    fn draw(
        &self,
        frame: &mut RecordingFrame<'_>,
        _src: Rectangle<f64, BufferCoords>,
        dst: Rect,
        damage: &[Rect],
        _opaque_regions: &[Rect],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), RecordingError> {
        if !self.cursor {
            return frame.draw_solid(dst, damage, self.color);
        }
        RecordingRenderer::effects(frame).begin_cursor(self.geometry)?;
        frame.draw_solid(
            self.geometry,
            &[Rectangle::from_size(self.geometry.size)],
            self.color,
        )?;
        RecordingRenderer::effects(frame).end_cursor()
    }
}

/// What a buffer shows of the cursor, as far as the frames drawn into it tell.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Shown {
    Nothing,
    At(Rect),
    /// Part of a cursor that a later frame did not repaint whole.
    Broken(Rect),
}

/// The pixels of `rects`, offset by `at`.
fn pixels(rects: &[Rect], at: (i32, i32)) -> BTreeSet<(i32, i32)> {
    rects
        .iter()
        .flat_map(|r| {
            let (x0, y0) = (at.0 + r.loc.x, at.1 + r.loc.y);
            (y0..y0 + r.size.h).flat_map(move |y| (x0..x0 + r.size.w).map(move |x| (x, y)))
        })
        .collect()
}

/// The pixels a frame repaints outside its cursor, and the cursor's region it draws.
fn repainted_and_cursor(ops: &[RecordedOp]) -> (BTreeSet<(i32, i32)>, Option<Rect>) {
    let mut repainted = BTreeSet::new();
    let mut cursor = None;
    let mut in_cursor = false;
    for op in ops {
        match op {
            RecordedOp::BeginCursor { region } => {
                assert!(cursor.is_none(), "a frame draws one cursor: {ops:?}");
                in_cursor = true;
                cursor = Some(*region);
            }
            RecordedOp::EndCursor => in_cursor = false,
            _ if in_cursor => {}
            RecordedOp::Clear { at, .. } => repainted.extend(pixels(at, (0, 0))),
            RecordedOp::Solid { dst, damage, .. } => {
                repainted.extend(pixels(damage, (dst.loc.x, dst.loc.y)));
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(!in_cursor, "a cursor not ended: {ops:?}");
    (repainted, cursor)
}

/// What a buffer shows of the cursor after the frame of `ops` was drawn into it, having
/// shown `before`: the cursor the frame draws (the encode rewrites its region from the
/// cursor tile), else the one it showed, unless the frame repainted the scene over it. A
/// cursor left in part, or beside the one drawn, is broken.
fn after_frame(before: Shown, ops: &[RecordedOp]) -> Shown {
    let (mut repainted, drawn) = repainted_and_cursor(ops);
    if let Some(drawn) = drawn {
        repainted.extend(pixels(&[drawn], (0, 0)));
    }
    let left = match before {
        Shown::At(old) | Shown::Broken(old) => {
            let old_pixels = pixels(&[old], (0, 0));
            if old_pixels.is_subset(&repainted) {
                Shown::Nothing
            } else if old_pixels.is_disjoint(&repainted) {
                before
            } else {
                Shown::Broken(old)
            }
        }
        Shown::Nothing => Shown::Nothing,
    };
    match (drawn, left) {
        (Some(new), Shown::Nothing) => Shown::At(new),
        (Some(_), Shown::At(old) | Shown::Broken(old)) => Shown::Broken(old),
        (None, left) => left,
    }
}

/// A 64x48 output with a background, a spot away from the cursor and a cursor, presented
/// on the fake chain; it follows what each buffer shows of the cursor.
struct CursorRig {
    renderer: RecordingRenderer,
    presenter: DrmPresenter<Chain>,
    background: Part,
    spot: Part,
    cursor: Part,
    buffers: Vec<(Dmabuf, Shown)>,
    frames: usize,
    /// The chain follows it while it lives.
    _output: Output,
}

impl CursorRig {
    fn new() -> Self {
        let output = output();
        let mut chain = chain(&output, &TtyJournal::new());
        chain.set_planes(FakePlanes {
            cursor: true,
            ..FakePlanes::default()
        });
        Self {
            renderer: RecordingRenderer::new(),
            presenter: DrmPresenter::new(chain),
            background: Part::solid(rect(0, 0, W, H), GREY),
            spot: Part::solid(rect(48, 36, 8, 8), RED),
            cursor: Part::cursor(rect(4, 4, 8, 8)),
            buffers: Vec::new(),
            frames: 0,
            _output: output,
        }
    }

    /// A rig in the steady state with the cursor on the plane: the spot was changed on two
    /// frames and presented until a present had nothing to draw, so that every buffer in
    /// turn has known contents (see `Rig::warm`).
    fn warm() -> Self {
        let mut rig = Self::new();
        for _ in 0..2 {
            rig.spot.recolor();
            rig.frame(CursorPlane::Takes);
        }
        for _ in 0..super::SETTLE_FRAMES {
            if rig.frame(CursorPlane::Takes).0 == PresentOutcome::Skipped {
                return rig;
            }
        }
        panic!("the output did not settle");
    }

    /// Presents the unchanged desk with the cursor plane `plane` until a present has nothing
    /// to draw: what each drawn frame repainted outside its cursor.
    fn settle(&mut self, plane: CursorPlane) -> Vec<BTreeSet<(i32, i32)>> {
        let mut repainted = Vec::new();
        for _ in 0..super::SETTLE_FRAMES {
            match self.frame(plane) {
                (PresentOutcome::Skipped, _) => return repainted,
                (_, Some(ops)) => repainted.push(repainted_and_cursor(&ops).0),
                (_, None) => {}
            }
        }
        panic!("the output did not settle");
    }

    fn move_cursor_by(&mut self, dx: i32, dy: i32) {
        let loc = &mut self.cursor.geometry.loc;
        loc.x = (loc.x + dx).rem_euclid(32);
        loc.y = (loc.y + dy).rem_euclid(24);
    }

    /// Presents the desk with the cursor plane `plane` and flips the frame: its outcome, and
    /// the recorded ops of the GPU's frame, if it drew one. The outcome says the cursor was
    /// not taken exactly when the plane refused it.
    fn frame(&mut self, plane: CursorPlane) -> (PresentOutcome, Option<Vec<RecordedOp>>) {
        self.frames += 1;
        if plane == CursorPlane::Refuses {
            self.presenter
                .chain_mut()
                .refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
        }
        let elements = [
            self.cursor.element(),
            self.spot.element(),
            self.background.element(),
        ];
        let recorded = self.renderer.frames().len();
        let outcome = self
            .presenter
            .present(&mut self.renderer, &elements, CURSOR_PLANE)
            .expect("a successful present");
        let mut ops = None;
        if let PresentOutcome::Queued(frame, planes) = &outcome {
            assert_eq!(
                planes.cursor == CursorOutcome::NotTaken(NotTakenAt::Test),
                plane == CursorPlane::Refuses,
                "frame {}: {:?}",
                self.frames,
                planes.cursor
            );
            self.presenter
                .flipped()
                .expect("a flip never fails")
                .expect("a flip was pending");
            let screen = self
                .presenter
                .chain()
                .on_screen()
                .expect("a buffer on screen");
            if frame.gpu_work.is_some() {
                assert_eq!(self.renderer.frames().len(), recorded + 1, "one GPU frame");
                let drawn = self.renderer.frames()[recorded].ops.clone();
                let shown = self.shown(&screen);
                let after = after_frame(shown, &drawn);
                self.set_shown(screen, after);
                ops = Some(drawn);
            } else {
                assert_eq!(self.renderer.frames().len(), recorded, "no GPU work");
            }
        } else {
            assert_eq!(self.renderer.frames().len(), recorded, "nothing drawn");
        }
        self.assert_shown_once();
        (outcome, ops)
    }

    fn shown(&self, buffer: &Dmabuf) -> Shown {
        self.buffers
            .iter()
            .find(|(b, _)| b == buffer)
            .map_or(Shown::Nothing, |(_, shown)| *shown)
    }

    fn set_shown(&mut self, buffer: Dmabuf, shown: Shown) {
        match self.buffers.iter_mut().find(|(b, _)| *b == buffer) {
            Some(entry) => entry.1 = shown,
            None => self.buffers.push((buffer, shown)),
        }
    }

    /// The cursor shows exactly once, at its place: on the plane, or in the buffer on screen.
    fn assert_shown_once(&self) {
        let chain = self.presenter.chain();
        let on_plane = chain.on_screen_cursor();
        let in_buffer = chain
            .on_screen()
            .map_or(Shown::Nothing, |buffer| self.shown(&buffer));
        let at = self.cursor.geometry;
        match (on_plane, in_buffer) {
            (Some(plane), Shown::Nothing) => assert_eq!(plane, at, "frame {}", self.frames),
            (None, Shown::At(drawn)) => assert_eq!(drawn, at, "frame {}", self.frames),
            other => panic!(
                "frame {}: the cursor at {at:?} shows as (plane, buffer) {other:?}",
                self.frames
            ),
        }
    }
}

/// m5a-plan 3 の 12: a cursor that the plane refuses is rendered by the same frame, on the
/// primary plane, in its tile; a cursor the plane takes is not drawn, and a cursor that only
/// moves on the plane gives the GPU no work. A cursor that joins or leaves the primary
/// plane's elements moves every element behind it by one in Smithay's damage tracker, which
/// draws each of them again in full (`damage/mod.rs:541-575`, the z-index of
/// `ElementInstanceState`): the frame of each change is drawn in full. A refused cursor
/// that moves draws its two rectangles only, as a composited cursor does. Through every
/// change the cursor shows exactly once.
#[test]
fn a_cursor_the_plane_refuses_is_drawn_by_the_same_frame_exactly_once() {
    let full = pixels(&[rect(0, 0, W, H)], (0, 0));
    let mut rig = CursorRig::warm();

    rig.move_cursor_by(3, 2);
    let (outcome, ops) = rig.frame(CursorPlane::Takes);
    assert!(
        matches!(&outcome, PresentOutcome::Queued(f, _) if f.gpu_work.is_none()),
        "a cursor that moves on the plane: {outcome:?}"
    );
    assert!(ops.is_none());

    let at = rig.cursor.geometry;
    let (_, ops) = rig.frame(CursorPlane::Refuses);
    let (repainted, cursor) = repainted_and_cursor(&ops.expect("the refused cursor is drawn"));
    assert_eq!(cursor, Some(at), "drawn by the same frame, in its tile");
    assert_eq!(
        repainted, full,
        "the cursor joined the primary plane's elements"
    );
    assert_eq!(
        rig.settle(CursorPlane::Refuses),
        std::slice::from_ref(&full),
        "the other buffer catches up on the full frame"
    );

    let old = rig.cursor.geometry;
    rig.move_cursor_by(5, 1);
    let new = rig.cursor.geometry;
    let (_, ops) = rig.frame(CursorPlane::Refuses);
    let (repainted, cursor) = repainted_and_cursor(&ops.expect("the moved cursor is drawn"));
    assert_eq!(cursor, Some(new));
    assert!(
        repainted.is_superset(&pixels(&[old, new], (0, 0)))
            && repainted.is_subset(&pixels(&[old.merge(new)], (0, 0))),
        "a refused cursor that moves costs what a composited one does: its two rectangles \
         (merged by the damage tracker when they overlap): {repainted:?}"
    );

    rig.spot.recolor();
    rig.frame(CursorPlane::Refuses);
    rig.spot.recolor();
    rig.frame(CursorPlane::Refuses);

    let (_, ops) = rig.frame(CursorPlane::Takes);
    let (repainted, cursor) = repainted_and_cursor(&ops.expect("the scene under it is drawn"));
    assert_eq!(cursor, None, "on the plane again: not drawn");
    assert_eq!(
        repainted, full,
        "the cursor left the primary plane's elements"
    );
    assert_eq!(rig.settle(CursorPlane::Takes), [full]);

    rig.spot.recolor();
    rig.move_cursor_by(-7, 4);
    rig.frame(CursorPlane::Refuses);
    rig.frame(CursorPlane::Takes);
    rig.frame(CursorPlane::Refuses);
    rig.frame(CursorPlane::Refuses);
}

/// A scripted mix of frames (the plane takes or refuses the cursor; the cursor moves or not;
/// the scene changes away from the cursor or not): the cursor shows exactly once in each,
/// whichever buffer is on screen.
#[test]
fn a_scripted_mix_of_taken_and_refused_cursors_shows_the_cursor_exactly_once() {
    let mut rig = CursorRig::new();
    let mut seed: u32 = 0x5eed_c0de;
    let mut next = |n: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) % n
    };
    let (mut taken, mut refused) = (0, 0);
    for _ in 0..400 {
        let plane = if next(3) == 0 {
            refused += 1;
            CursorPlane::Refuses
        } else {
            taken += 1;
            CursorPlane::Takes
        };
        match next(4) {
            0 => {
                let (dx, dy) = (
                    i32::try_from(next(9)).expect("small") - 4,
                    i32::try_from(next(7)).expect("small") - 3,
                );
                rig.move_cursor_by(dx, dy);
            }
            1 => rig.spot.recolor(),
            2 => {
                rig.move_cursor_by(2, 0);
                rig.spot.recolor();
            }
            _ => {}
        }
        rig.frame(plane);
        assert_eq!(
            rig.presenter.chain().on_screen_cursor().is_some(),
            plane == CursorPlane::Takes,
            "frame {}: the plane shows the cursor it takes",
            rig.frames
        );
    }
    assert!(taken > 100 && refused > 100, "{taken} {refused}");
}

/// After `composite_next` (a device rebuild) the next frame shows no cursor on a plane: the
/// GPU draws it, with the whole output.
#[test]
fn composite_next_draws_the_cursor_on_the_primary_plane() {
    let mut rig = CursorRig::warm();
    assert!(rig.presenter.chain().on_screen_cursor().is_some());

    rig.presenter.composite_next();
    let at = rig.cursor.geometry;
    let (outcome, ops) = rig.frame(CursorPlane::Takes);

    assert!(matches!(&outcome, PresentOutcome::Queued(f, _) if f.gpu_work.is_some()));
    let (repainted, cursor) = repainted_and_cursor(&ops.expect("composited"));
    assert_eq!(cursor, Some(at));
    assert_eq!(repainted, pixels(&[rect(0, 0, W, H)], (0, 0)), "in full");
    assert_eq!(rig.presenter.chain().on_screen_cursor(), None);

    let (_, ops) = rig.frame(CursorPlane::Takes);
    let (_, cursor) = repainted_and_cursor(&ops.expect("the scene under the cursor"));
    assert_eq!(cursor, None, "back on the plane");
}
