// SPDX-License-Identifier: GPL-3.0-or-later
//! A decoration node's fill drawn by a user's shader (m7-plan 4.7's UI fill ABI v1; G6): the
//! shader fills the node's cache texture (an offscreen image, `Rgba16Float`) over its physical
//! size with `plane.vert` and the 256-byte block of ABI v1, which a draw of the frame then
//! composites as an image fill (the node's shape, corners, clip and opacity are the caller's).
//!
//! | How | Recorded | Binding 1 |
//! |---|---|---|
//! | queued ([`Renderer::queue_user_fill`](crate::Renderer::queue_user_fill)): a cached fill, or one a layer draws | by the next frame's submission, before its layer draws (they may sample it) | the transparent 1×1 image |
//! | drawn now ([`FrameRecorder::draw_user_fill`](crate::FrameRecorder::draw_user_fill)): a fill that reads the backdrop | in the frame's drawing order, right after the capture of its backdrop | that capture (`BackdropEffect::Copy`), else the transparent image |
//!
//! Each fill is a candidate of its frame's common budget ([`UserBudget`]), of its physical
//! area and its shader's cost: the queued ones first (they are submitted first), then the
//! user draws of the layers the submission records, then those drawn now in their order, then
//! the frame's other user draws. A fill the budget refuses, or
//! whose pipeline the frame's lookup does not hold, keeps its target's previous content (a
//! queued one stays queued for the next frame); a target that never had any is cleared to
//! transparent instead (the fallback), so that what samples it never reads undefined pixels.

use koke_geom::{Buffer, Framebuffer, Rect, Size};
use koke_gpu::Load;

use crate::ops::UserValues;
use crate::plan::{Draw, DrawPass, PipelineKind, Push, Source};
use crate::user_budget::{UserBudget, UserShaderCost, UserVerdict};
use crate::user_lookup::UserDrawKey;

/// The version of the state word ABI v1 passes (`koke_state.x`).
pub const STATE_VERSION: u32 = 1;

/// How a user's shader fills a node's cache texture (ABI v1 of `SHADER_KIND_UI_FILL`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UserFillDraw {
    /// Its pipeline (a `plane.vert` one: [`UserDrawKey::vertex`] is `Plane`).
    pub pipeline: UserDrawKey,
    /// The node: physical width and height, logical width and height (`koke_size`). The
    /// shader fills the target's top-left physical width × height pixels.
    pub size: [f32; 4],
    /// Seconds since the node showed, for an animated fill; else 0 (`koke_tsx.x`).
    pub time: f32,
    /// The output's scale (`koke_tsx.y`).
    pub scale: f32,
    /// The state word's bits: bit n − 1 holds when stage 3's `UiStateAtom` n holds, 1 HOVERED to
    /// 13 XWAYLAND; stage 5's CAPTURED is never in it (`koke_state.y`, version 1).
    pub state: u32,
    /// Its user values (`p[4]`; missing ones 0).
    pub values: UserValues,
}

impl UserFillDraw {
    /// The physical pixels it fills: its physical size, rounded up (none if it is empty or
    /// not finite).
    pub fn physical(&self) -> Option<(u32, u32)> {
        let side = |v: f32| (v.is_finite() && v > 0.0).then(|| v.ceil() as u32);
        Some((side(self.size[0])?, side(self.size[1])?))
    }

    /// The physical area the common budget counts of it (0 for one that fills nothing).
    pub fn area(&self) -> u64 {
        self.physical()
            .map_or(0, |(w, h)| u64::from(w) * u64::from(h))
    }
}

/// The block of a UI fill (ABI v1, 256 bytes): `plane.vert`'s `Plane` (four corners in clip
/// coordinates, the drawn rectangle in the node's logical px), `koke_size`, `koke_tsx`
/// (time, scale, 0, 0), `koke_state` (version, bits, 0, 0), `p[4]`, then 64 bytes of 0.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct UserFillPush {
    corners: [[f32; 4]; 4],
    drawn: [f32; 4],
    size: [f32; 4],
    tsx: [f32; 4],
    state: [u32; 4],
    p: [f32; 16],
}

impl UserFillPush {
    /// The block of `draw` on a target of `target` size: its corners cover the target's
    /// top-left physical size of the node (cut to the target); `None` for a fill of nothing.
    pub(crate) fn new(draw: &UserFillDraw, target: Size<i32, Buffer>) -> Option<Self> {
        let (w, h) = draw.physical()?;
        let (tw, th) = (f64::from(target.w()), f64::from(target.h()));
        if tw <= 0.0 || th <= 0.0 {
            return None;
        }
        let right = (2.0 * f64::from(w).min(tw) / tw - 1.0) as f32;
        let bottom = (2.0 * f64::from(h).min(th) / th - 1.0) as f32;
        let corner = |x: f32, y: f32| [x, y, 0.0, 1.0];
        Some(Self {
            corners: [
                corner(-1.0, -1.0),
                corner(right, -1.0),
                corner(-1.0, bottom),
                corner(right, bottom),
            ],
            drawn: [0.0, 0.0, draw.size[2], draw.size[3]],
            size: draw.size,
            tsx: [draw.time, draw.scale, 0.0, 0.0],
            state: [STATE_VERSION, draw.state, 0, 0],
            p: *draw.values.get(),
        })
    }

    /// Writes the block's bytes (std430, native order): 256.
    pub(crate) fn write_to(&self, out: &mut crate::plan::PushBytes) {
        for corner in &self.corners {
            out.push_f32s(corner);
        }
        out.push_f32s(&self.drawn);
        out.push_f32s(&self.size);
        out.push_f32s(&self.tsx);
        for &v in &self.state {
            out.push_u32(v);
        }
        out.push_f32s(&self.p);
        out.pad_to(256);
    }

    /// The block's bytes (std430, native order): 256.
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> crate::plan::PushBytes {
        let mut out = crate::plan::PushBytes::new();
        self.write_to(&mut out);
        out
    }
}

/// The pass that fills a target of `target` size with `draw`, binding 1 reading `second`
/// (the transparent image, or a backdrop): cleared, then one draw over the node's physical
/// size within the target. `None` for a fill of nothing.
pub(crate) fn fill_pass(
    draw: &UserFillDraw,
    target: Size<i32, Buffer>,
    second: Source,
) -> Option<DrawPass> {
    let push = UserFillPush::new(draw, target)?;
    let (w, h) = draw.physical()?;
    let right = i32::try_from(w).ok()?.min(target.w());
    let bottom = i32::try_from(h).ok()?.min(target.h());
    let scissor = Rect::<i32, Framebuffer>::from_edges(0, 0, right, bottom).ok()?;
    let area = Rect::from_size(Size::new(target.w(), target.h()).ok()?);
    Some(DrawPass {
        load: Load::Clear([0.0; 4]),
        area,
        draws: vec![Draw {
            pipeline: PipelineKind::User(draw.pipeline),
            scissor,
            push: Push::UserFill(push),
            source: None,
            second: Some(second),
        }],
    })
}

/// What binding 1 of a fill drawn in the frame's order reads.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum FillSecond {
    /// The transparent 1×1 image.
    Blank,
    /// The capture of its backdrop.
    Backdrop,
}

/// What a fill does in a submission.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum FillVerdict {
    /// Not decided (a submission without a frame records nothing of it).
    #[default]
    Undecided,
    /// Its shader fills the target.
    Draw,
    /// The target is cleared to transparent: the fill does not draw, and it had no content.
    Clear,
    /// The target keeps its content: the fill does not draw.
    Keep,
}

/// What a fill of `draw` does in a frame whose budget is `budget` (it counts there if it
/// draws), on a target that `filled` says had content, `ready` giving the cost of a ready
/// pipeline's shader.
pub(crate) fn verdict(
    draw: &UserFillDraw,
    filled: bool,
    budget: &mut UserBudget,
    ready: &impl Fn(&UserDrawKey) -> Option<UserShaderCost>,
) -> FillVerdict {
    let draws = draw.physical().is_some()
        && ready(&draw.pipeline)
            .is_some_and(|cost| budget.admit(draw.area(), cost) == UserVerdict::Draw);
    match (draws, filled) {
        (true, _) => FillVerdict::Draw,
        (false, false) => FillVerdict::Clear,
        (false, true) => FillVerdict::Keep,
    }
}

/// What the fills need to know of a target.
pub(crate) trait FillTarget {
    /// True if both are the same image.
    fn same(&self, other: &Self) -> bool;
    /// True if a submission the queue accepted filled it.
    fn has_contents(&self) -> bool;
    /// A submission the queue accepted filled it.
    fn filled(&self);
}

impl FillTarget for crate::Texture {
    fn same(&self, other: &Self) -> bool {
        crate::Texture::same(self, other)
    }

    fn has_contents(&self) -> bool {
        crate::Texture::has_contents(self)
    }

    fn filled(&self) {
        self.mark_filled();
    }
}

/// A fill queued for the next frame's submission.
#[derive(Debug)]
pub(crate) struct QueuedFill<T> {
    pub(crate) target: T,
    pub(crate) draw: UserFillDraw,
    pub(crate) verdict: FillVerdict,
}

/// The fills queued for the next frame's submission (the module documentation): one a target.
#[derive(Debug)]
pub(crate) struct PendingFills<T> {
    queued: Vec<QueuedFill<T>>,
}

impl<T> Default for PendingFills<T> {
    fn default() -> Self {
        Self { queued: Vec::new() }
    }
}

impl<T: FillTarget + Clone> PendingFills<T> {
    /// Queues the fill of `target` by `draw`, replacing a queued fill of it in its place.
    pub(crate) fn queue(&mut self, target: &T, draw: UserFillDraw) {
        let fill = QueuedFill {
            target: target.clone(),
            draw,
            verdict: FillVerdict::Undecided,
        };
        match self.queued.iter_mut().find(|q| q.target.same(target)) {
            Some(queued) => *queued = fill,
            None => self.queued.push(fill),
        }
    }

    /// Whether a fill of `target` waits for a frame's submission.
    pub(crate) fn is_pending(&self, target: &T) -> bool {
        self.queued.iter().any(|q| q.target.same(target))
    }

    /// Takes back the queued fill of `target`: false if none was.
    pub(crate) fn cancel(&mut self, target: &T) -> bool {
        let before = self.queued.len();
        self.queued.retain(|q| !q.target.same(target));
        self.queued.len() != before
    }

    /// Whether any fill is queued.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.queued.is_empty()
    }

    /// Decides each queued fill for a frame, in order, against `budget` ([`verdict`]).
    pub(crate) fn admit(
        &mut self,
        budget: &mut UserBudget,
        ready: &impl Fn(&UserDrawKey) -> Option<UserShaderCost>,
    ) {
        for fill in &mut self.queued {
            fill.verdict = verdict(&fill.draw, fill.target.has_contents(), budget, ready);
        }
    }

    /// The fills the frame records: those it draws or clears.
    pub(crate) fn recorded(&self) -> impl Iterator<Item = &QueuedFill<T>> {
        self.queued
            .iter()
            .filter(|q| matches!(q.verdict, FillVerdict::Draw | FillVerdict::Clear))
    }

    /// After a submission (`accepted`: the queue took it): a drawn fill is no longer queued
    /// and its target was filled, as was a cleared one, which stays queued; every verdict is
    /// undecided again.
    pub(crate) fn settle(&mut self, accepted: bool) {
        if accepted {
            for fill in &self.queued {
                if matches!(fill.verdict, FillVerdict::Draw | FillVerdict::Clear) {
                    fill.target.filled();
                }
            }
            self.queued.retain(|q| q.verdict != FillVerdict::Draw);
        }
        self.undecide();
    }

    /// Every verdict undecided again, for a submission without a frame: it records none of
    /// the fills, so its settling must not take as drawn what a frame that failed before
    /// its own settling decided (J-7431).
    pub(crate) fn undecide(&mut self) {
        for fill in &mut self.queued {
            fill.verdict = FillVerdict::Undecided;
        }
    }
}

/// A fill a frame draws now (it reads the backdrop): its target, how, the capture binding 1
/// reads, and what it does in the frame.
#[derive(Debug)]
pub(crate) struct LiveFill<T> {
    pub(crate) target: T,
    pub(crate) draw: UserFillDraw,
    pub(crate) backdrop: Option<crate::BackdropKey>,
    pub(crate) verdict: FillVerdict,
}

#[cfg(test)]
mod tests;
