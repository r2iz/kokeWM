// SPDX-License-Identifier: GPL-3.0-or-later
//! The offscreen draws waiting for the next submission (ADR-003's M4 addendum, 2 and 4):
//! queued on the renderer, not on a frame, so that whichever submission comes next (an
//! output's frame, a capture-only encode, a flush of the uploads) records them: the
//! snapshots first, before its uploads, and the layers after them, each in the order their
//! sampling needs.

use koke_gpu::{ContractError, GpuError, SubmitError};

use crate::ops::DrawOp;
use crate::renderer::RenderError;
use crate::texture::Texture;

/// An offscreen draw queued for the next submission ([`Renderer::draw_layer`],
/// [`Renderer::draw_snapshot`]): while it is pending ([`Renderer::is_draw_pending`]) no
/// submission has recorded it; once it is not, a submission recorded it, or it was replaced,
/// cancelled or dropped. A draw is dropped when it cannot be recorded, and so is every draw
/// that samples its image, directly or through other draws, or the image of a cancelled
/// draw; the renderer tells the dropped draws once ([`Renderer::take_dropped_draws`]).
///
/// [`Renderer::draw_layer`]: crate::Renderer::draw_layer
/// [`Renderer::draw_snapshot`]: crate::Renderer::draw_snapshot
/// [`Renderer::is_draw_pending`]: crate::Renderer::is_draw_pending
/// [`Renderer::take_dropped_draws`]: crate::Renderer::take_dropped_draws
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct OffscreenDraw(u64);

/// Where a submission records a pending draw.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// A snapshot: first, before the submission's uploads, so that it copies what the
    /// textures showed until then (ADR-014's M4 addendum, 4). It samples no offscreen image.
    Snapshot,
    /// A layer: after the uploads, after the draws of the images it samples.
    Layer,
    /// A thumbnail: after the layers (it samples them), then its mip chain is filled from
    /// its first level. No layer samples a thumbnail.
    Thumbnail,
}

/// What a pending draw needs to know of a texture.
pub(crate) trait DrawTarget {
    /// True if both are the same texture.
    fn same(&self, other: &Self) -> bool;
    /// True if it is an image offscreen passes can draw.
    fn is_offscreen(&self) -> bool;
    /// A submission the queue accepted drew its whole image.
    fn filled(&self);
    /// True once a submission the queue accepted drew its image (until it is leased anew).
    fn has_contents(&self) -> bool;
}

impl DrawTarget for Texture {
    fn same(&self, other: &Self) -> bool {
        Texture::same(self, other)
    }

    fn is_offscreen(&self) -> bool {
        Texture::is_offscreen(self)
    }

    fn filled(&self) {
        self.mark_filled();
    }

    fn has_contents(&self) -> bool {
        Texture::has_contents(self)
    }
}

/// The offscreen draws waiting for a submission that the queue accepts.
#[derive(Debug)]
pub(crate) struct PendingOffscreen<T> {
    next: u64,
    draws: Vec<Pending<T>>,
    /// The draws dropped since [`take_dropped`](Self::take_dropped).
    dropped: Vec<OffscreenDraw>,
}

/// Which of the draws [`PendingOffscreen::remove_with_samplers`] removes are told as dropped.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Told {
    /// Every one (a draw that could not be recorded, and those taken with it).
    All,
    /// Only those taken along with the chosen ones (a cancel: its caller knows of those).
    TakenAlong,
}

#[derive(Debug)]
struct Pending<T> {
    id: OffscreenDraw,
    phase: Phase,
    target: T,
    ops: Vec<DrawOp<T>>,
}

impl<T> Default for PendingOffscreen<T> {
    fn default() -> Self {
        Self {
            next: 0,
            draws: Vec::new(),
            dropped: Vec::new(),
        }
    }
}

impl<T: DrawTarget + Clone> PendingOffscreen<T> {
    /// Queues the whole redraw of `target` by `ops`, recorded in `phase`. It replaces a
    /// pending draw of the same target, in its place. Refused: a target that is not an
    /// offscreen image (`MissingUsage`), a snapshot that samples an offscreen image
    /// ([`RenderError::SnapshotOfOffscreen`]: it would copy what an earlier submission drew
    /// there, or undefined pixels), and a draw that samples its own target, directly or
    /// through the pending draws it samples (`TargetIsInput`), which no submission could
    /// record.
    pub(crate) fn queue(
        &mut self,
        target: &T,
        ops: Vec<DrawOp<T>>,
        phase: Phase,
    ) -> Result<OffscreenDraw, RenderError> {
        if !target.is_offscreen() {
            return Err(contract(ContractError::MissingUsage {
                needed: "render_target (an offscreen image)",
            }));
        }
        if phase == Phase::Snapshot
            && ops
                .iter()
                .any(|op| op.textures().any(DrawTarget::is_offscreen))
        {
            return Err(RenderError::SnapshotOfOffscreen);
        }
        let id = OffscreenDraw(self.next);
        let draw = Pending {
            id,
            phase,
            target: target.clone(),
            ops,
        };
        let replaced = match self.draws.iter().position(|d| d.target.same(target)) {
            Some(at) => Some((at, std::mem::replace(&mut self.draws[at], draw))),
            None => {
                self.draws.push(draw);
                None
            }
        };
        if self.order().is_none() {
            match replaced {
                Some((at, replaced)) => self.draws[at] = replaced,
                None => {
                    self.draws.pop();
                }
            }
            return Err(contract(ContractError::TargetIsInput));
        }
        self.next += 1;
        Ok(id)
    }

    /// Cancels the pending draw `draw`: no submission will record it, nor the draws that
    /// sample its image, directly or through others, which are dropped (and told). False if
    /// it is not pending.
    pub(crate) fn cancel(&mut self, draw: OffscreenDraw) -> bool {
        !self
            .remove_with_samplers(|d| d.id == draw, Told::TakenAlong)
            .is_empty()
    }

    /// Cancels every pending draw.
    pub(crate) fn cancel_all(&mut self) {
        self.draws.clear();
    }

    /// Cancels every pending draw of `phase`, and returns them. The draws of the other
    /// phases stay, but for those that sample a cancelled draw's image, directly or through
    /// others, which are dropped (and told).
    pub(crate) fn cancel_phase(&mut self, phase: Phase) -> Vec<OffscreenDraw> {
        self.remove_with_samplers(|d| d.phase == phase, Told::TakenAlong)
    }

    /// True while no submission has recorded `draw`, and it was not replaced, cancelled or
    /// dropped.
    pub(crate) fn is_pending(&self, draw: OffscreenDraw) -> bool {
        self.draws.iter().any(|d| d.id == draw)
    }

    /// The pending draw of `target`, if there is one.
    pub(crate) fn pending_draw_of(&self, target: &T) -> Option<OffscreenDraw> {
        self.draws
            .iter()
            .find(|d| d.target.same(target))
            .map(|d| d.id)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.draws.is_empty()
    }

    /// True if a submission that samples `target` shows something drawn there: a draw of it
    /// was recorded since its lease, or one is pending (the submission records it first). A
    /// target whose only draw was dropped holds undefined pixels, perhaps an earlier
    /// lessee's.
    pub(crate) fn shows_contents(&self, target: &T) -> bool {
        target.has_contents() || self.pending_draw_of(target).is_some()
    }

    /// Records every pending draw of `phase` with `record`, each after the draws whose
    /// targets it samples. They stay pending until [`settle`](Self::settle). A draw that
    /// cannot be recorded is dropped with its error, which is returned, and so are the draws
    /// that sample its target, directly or through other draws (they would read its
    /// undefined or stale pixels): the next submission records the others without them.
    /// True if a draw was recorded.
    pub(crate) fn record<E>(
        &mut self,
        phase: Phase,
        mut record: impl FnMut(&T, &[DrawOp<T>]) -> Result<(), E>,
    ) -> Result<bool, E> {
        let order = self
            .order()
            .expect("queue refuses the draws whose sampling has a cycle");
        let mut recorded = false;
        for &i in order.iter().filter(|&&i| self.draws[i].phase == phase) {
            let draw = &self.draws[i];
            if let Err(e) = record(&draw.target, &draw.ops) {
                let id = draw.id;
                self.remove_with_samplers(|d| d.id == id, Told::All);
                return Err(e);
            }
            recorded = true;
        }
        Ok(recorded)
    }

    /// Lets `visit` change the operations of every pending draw of `phase`, in the order a
    /// submission records them (a frame turns the user draws of its layers that its common
    /// budget refuses into their fallbacks so; J-7313).
    pub(crate) fn visit_ops_mut(
        &mut self,
        phase: Phase,
        mut visit: impl FnMut(&T, &mut [DrawOp<T>]),
    ) {
        let order = self
            .order()
            .expect("queue refuses the draws whose sampling has a cycle");
        for i in order {
            let draw = &mut self.draws[i];
            if draw.phase == phase {
                visit(&draw.target, &mut draw.ops);
            }
        }
    }

    /// Whether a pending draw of `phase` holds a user draw ([`DrawOp::User`]).
    pub(crate) fn has_user_draws(&self, phase: Phase) -> bool {
        self.draws
            .iter()
            .filter(|d| d.phase == phase)
            .any(|d| d.ops.iter().any(|op| matches!(op, DrawOp::User { .. })))
    }

    /// The draws dropped since the last call, each told once.
    pub(crate) fn take_dropped(&mut self) -> Vec<OffscreenDraw> {
        std::mem::take(&mut self.dropped)
    }

    /// Removes the draws that `chosen` picks and every draw that samples a removed draw's
    /// target, directly or through others; tells the removed draws as dropped (those taken
    /// along only, or all as `told` says), and returns the ones `chosen` picked.
    fn remove_with_samplers(
        &mut self,
        chosen: impl Fn(&Pending<T>) -> bool,
        told: Told,
    ) -> Vec<OffscreenDraw> {
        let picked: Vec<bool> = self.draws.iter().map(&chosen).collect();
        let mut dropped = picked.clone();
        let mut grew = true;
        while grew {
            grew = false;
            for (i, draw) in self.draws.iter().enumerate() {
                if !dropped[i]
                    && self
                        .draws
                        .iter()
                        .zip(&dropped)
                        .any(|(other, &gone)| gone && samples_texture(&draw.ops, &other.target))
                {
                    dropped[i] = true;
                    grew = true;
                }
            }
        }
        let mut flags = dropped.into_iter().zip(picked);
        let (tells, mut picked_ids) = (&mut self.dropped, Vec::new());
        self.draws.retain(|d| {
            let (gone, picked) = flags.next().expect("flags for every draw");
            if picked {
                picked_ids.push(d.id);
            }
            if gone && (!picked || told == Told::All) {
                tells.push(d.id);
            }
            !gone
        });
        picked_ids
    }

    /// The order in which to record the pending draws (see [`record_order`]).
    fn order(&self) -> Option<Vec<usize>> {
        let samples: Vec<Vec<usize>> = self
            .draws
            .iter()
            .map(|draw| {
                self.draws
                    .iter()
                    .enumerate()
                    .filter(|(_, other)| samples_texture(&draw.ops, &other.target))
                    .map(|(j, _)| j)
                    .collect()
            })
            .collect();
        record_order(&samples)
    }

    /// Settles the pending draws after the submission they were recorded into, as the
    /// uploads are: gone if the queue accepted it (their targets then hold their contents;
    /// the fence errors come after the queueing) or the device was lost, kept otherwise.
    pub(crate) fn settle<F>(&mut self, submitted: &Result<F, SubmitError>) {
        match submitted {
            Ok(_) | Err(SubmitError::FenceExport(_) | SubmitError::FenceAttach(_)) => {
                for draw in self.draws.drain(..) {
                    draw.target.filled();
                }
            }
            Err(SubmitError::DeviceLost) => self.draws.clear(),
            Err(SubmitError::Gpu(_)) => {}
        }
    }
}

fn contract(e: ContractError) -> RenderError {
    RenderError::Gpu(GpuError::Contract(e))
}

/// True if one of `ops` samples `texture`.
fn samples_texture<T: DrawTarget>(ops: &[DrawOp<T>], texture: &T) -> bool {
    ops.iter()
        .any(|op| op.textures().any(|tex| tex.same(texture)))
}

/// An order in which to record draws so that each comes after the draws it samples:
/// `samples[i]` are the draws that draw `i` samples. Stable: draws that need no reordering
/// keep their order. `None` if the sampling has a cycle.
pub(crate) fn record_order(samples: &[Vec<usize>]) -> Option<Vec<usize>> {
    let mut placed = vec![false; samples.len()];
    let mut order = Vec::with_capacity(samples.len());
    while order.len() < samples.len() {
        let next = (0..samples.len())
            .find(|&i| !placed[i] && samples[i].iter().all(|&j| placed[j] && j != i))?;
        placed[next] = true;
        order.push(next);
    }
    Some(order)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use koke_geom::{Framebuffer, Rect, Transform};
    use koke_gpu::{ContractError, GpuError, SubmitError};

    use super::{DrawTarget, OffscreenDraw, PendingOffscreen, Phase, record_order};
    use crate::ops::{DrawOp, Filter, Premultiplied, TextureDraw};
    use crate::renderer::RenderError;

    #[derive(Clone, Debug)]
    struct Fake(Rc<(&'static str, bool, Cell<bool>)>);

    impl Fake {
        fn layer(name: &'static str) -> Self {
            Self(Rc::new((name, true, Cell::new(false))))
        }

        fn client(name: &'static str) -> Self {
            Self(Rc::new((name, false, Cell::new(false))))
        }

        fn name(&self) -> &'static str {
            self.0.0
        }

        fn is_filled(&self) -> bool {
            self.0.2.get()
        }
    }

    impl DrawTarget for Fake {
        fn same(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.0, &other.0)
        }

        fn is_offscreen(&self) -> bool {
            self.0.1
        }

        fn filled(&self) {
            self.0.2.set(true);
        }

        fn has_contents(&self) -> bool {
            self.is_filled()
        }
    }

    fn rect() -> Rect<i32, Framebuffer> {
        Rect::from_edges(0, 0, 8, 8).expect("a rect")
    }

    fn sample(tex: &Fake) -> DrawOp<Fake> {
        DrawOp::Texture {
            tex: tex.clone(),
            draw: TextureDraw {
                src: Rect::from_edges(0.0, 0.0, 8.0, 8.0).expect("a rect"),
                dst: rect(),
                uv_transform: Transform::Normal,
                y_invert: false,
                alpha: 1.0,
                filter: Filter::Nearest,
                color: Default::default(),
                added_rows: 0,
            },
            damage: vec![rect()],
            blend: true,
        }
    }

    fn solid() -> DrawOp<Fake> {
        DrawOp::Solid {
            color: Premultiplied([1.0; 4]),
            dst: rect(),
            damage: vec![rect()],
        }
    }

    fn contract(r: Result<OffscreenDraw, RenderError>) -> ContractError {
        match r {
            Err(RenderError::Gpu(GpuError::Contract(e))) => e,
            other => panic!("{other:?}"),
        }
    }

    /// The targets `pending` records in `phase`, in order.
    fn recorded_in(pending: &mut PendingOffscreen<Fake>, phase: Phase) -> Vec<&'static str> {
        let mut order = Vec::new();
        pending
            .record(phase, |target, _| {
                order.push(target.name());
                Ok::<_, ()>(())
            })
            .expect("recorded");
        order
    }

    /// The layers `pending` records, in order.
    fn recorded(pending: &mut PendingOffscreen<Fake>) -> Vec<&'static str> {
        recorded_in(pending, Phase::Layer)
    }

    #[test]
    fn record_order_puts_sampled_draws_first_and_is_stable() {
        assert_eq!(record_order(&[]), Some(vec![]));
        assert_eq!(record_order(&[vec![], vec![], vec![]]), Some(vec![0, 1, 2]));
        // 0 samples 2, 1 samples 0: 2, 0, 1.
        assert_eq!(
            record_order(&[vec![2], vec![0], vec![]]),
            Some(vec![2, 0, 1])
        );
        // 0 samples 1 and 2; 3 samples nothing and keeps its place after them.
        assert_eq!(
            record_order(&[vec![1, 2], vec![], vec![], vec![]]),
            Some(vec![1, 2, 0, 3])
        );
        assert_eq!(record_order(&[vec![1], vec![0]]), None, "a cycle");
        assert_eq!(record_order(&[vec![0]]), None, "a draw sampling itself");
    }

    /// A composite layer queued before the layer it samples is still recorded after it,
    /// and a redraw of the sampled layer, replacing its pending draw, keeps that order.
    #[test]
    fn draws_are_recorded_after_the_layers_they_sample() {
        let (plain, composite, other) = (Fake::layer("a"), Fake::layer("c"), Fake::layer("b"));
        let mut pending = PendingOffscreen::default();
        pending
            .queue(&composite, vec![sample(&plain)], Phase::Layer)
            .expect("queued");
        let first = pending
            .queue(&plain, vec![solid()], Phase::Layer)
            .expect("queued");
        pending
            .queue(&other, vec![solid()], Phase::Layer)
            .expect("queued");
        assert_eq!(recorded(&mut pending), ["a", "c", "b"]);

        let again = pending
            .queue(&plain, vec![solid()], Phase::Layer)
            .expect("a redraw");
        assert_ne!(first, again);
        assert!(!pending.is_pending(first), "replaced");
        assert!(pending.is_pending(again));
        assert_eq!(pending.pending_draw_of(&plain), Some(again));
        assert_eq!(recorded(&mut pending), ["a", "c", "b"]);
        assert!(
            pending.take_dropped().is_empty(),
            "a replaced draw is not dropped"
        );
    }

    #[test]
    fn a_draw_sampling_its_own_target_is_refused() {
        let (a, b) = (Fake::layer("a"), Fake::layer("b"));
        let mut pending = PendingOffscreen::default();
        assert!(matches!(
            contract(pending.queue(&a, vec![sample(&a)], Phase::Layer)),
            ContractError::TargetIsInput
        ));
        pending
            .queue(&a, vec![sample(&b)], Phase::Layer)
            .expect("a samples b");
        assert!(
            matches!(
                contract(pending.queue(&b, vec![sample(&a)], Phase::Layer)),
                ContractError::TargetIsInput
            ),
            "b samples a, which samples b"
        );
        assert!(
            pending.pending_draw_of(&b).is_none(),
            "the refused draw is not queued"
        );
        let kept = pending.pending_draw_of(&a).expect("a's draw");
        assert!(
            matches!(
                contract(pending.queue(&a, vec![sample(&a)], Phase::Layer)),
                ContractError::TargetIsInput
            ),
            "a redraw sampling itself"
        );
        assert_eq!(
            pending.pending_draw_of(&a),
            Some(kept),
            "the refused redraw leaves the draw it would have replaced"
        );
        assert_eq!(recorded(&mut pending), ["a"]);
    }

    #[test]
    fn only_offscreen_images_are_drawn() {
        let mut pending = PendingOffscreen::default();
        assert!(matches!(
            contract(pending.queue(&Fake::client("shm"), vec![solid()], Phase::Layer)),
            ContractError::MissingUsage { .. }
        ));
        assert!(matches!(
            contract(pending.queue(&Fake::client("shm"), vec![solid()], Phase::Snapshot)),
            ContractError::MissingUsage { .. }
        ));
        assert!(pending.is_empty());
    }

    #[test]
    fn a_cancelled_draw_is_not_recorded() {
        let (a, b) = (Fake::layer("a"), Fake::layer("b"));
        let mut pending = PendingOffscreen::default();
        let draw = pending
            .queue(&a, vec![solid()], Phase::Layer)
            .expect("queued");
        pending
            .queue(&b, vec![solid()], Phase::Layer)
            .expect("queued");
        assert!(pending.cancel(draw));
        assert!(!pending.cancel(draw), "cancelled once");
        assert!(!pending.is_pending(draw));
        assert_eq!(recorded(&mut pending), ["b"]);
        assert!(
            pending.take_dropped().is_empty(),
            "a cancelled draw is not dropped"
        );
    }

    /// The draws stay pending until a settle that saw the submission queued (or the device
    /// lost): a queue failure keeps them for the next submission. Only the targets of a
    /// submission the queue accepted hold their contents.
    #[test]
    fn draws_settle_as_uploads_do() {
        let (a, b) = (Fake::layer("a"), Fake::layer("b"));
        let mut pending = PendingOffscreen::default();
        let draw = pending
            .queue(&a, vec![solid()], Phase::Layer)
            .expect("queued");
        assert_eq!(recorded(&mut pending), ["a"]);
        assert!(pending.is_pending(draw), "recorded, not settled");
        pending.settle(&Err::<(), _>(SubmitError::Gpu(GpuError::Contract(
            ContractError::UploadAfterPass,
        ))));
        assert!(pending.is_pending(draw), "the queue did not accept it");
        assert!(!a.is_filled());
        pending.settle(&Err::<(), _>(SubmitError::DeviceLost));
        assert!(!pending.is_pending(draw));
        assert!(pending.is_empty());
        assert!(!a.is_filled(), "the device was lost");

        pending
            .queue(&b, vec![solid()], Phase::Snapshot)
            .expect("queued");
        assert_eq!(recorded_in(&mut pending, Phase::Snapshot), ["b"]);
        pending.settle(&Ok::<_, SubmitError>(()));
        assert!(pending.is_empty());
        assert!(b.is_filled(), "the accepted submission drew it");
    }

    /// The fence errors come after the queueing (Q1-3): the queue accepted the submission,
    /// so its draws are done and their targets hold their contents, as after a success.
    #[test]
    fn a_submission_queued_without_its_fence_fills_its_targets() {
        let fence_errors = [
            SubmitError::FenceExport(GpuError::Contract(ContractError::UploadAfterPass)),
            SubmitError::FenceAttach(koke_gpu::SyncError::NotDmabuf),
        ];
        for error in fence_errors {
            let (a, b) = (Fake::layer("a"), Fake::layer("b"));
            let mut pending = PendingOffscreen::default();
            let on_a = pending
                .queue(&a, vec![solid()], Phase::Snapshot)
                .expect("queued");
            let on_b = pending
                .queue(&b, vec![solid()], Phase::Layer)
                .expect("queued");
            assert_eq!(recorded_in(&mut pending, Phase::Snapshot), ["a"]);
            assert_eq!(recorded(&mut pending), ["b"]);
            pending.settle(&Err::<(), _>(error));
            assert!(!pending.is_pending(on_a) && !pending.is_pending(on_b));
            assert!(a.is_filled() && b.is_filled(), "the queue accepted it");
            assert!(pending.take_dropped().is_empty());
        }
    }

    /// Codex's review of the capdeco step (1): an image a submission samples shows something
    /// drawn only once a draw of it was recorded and accepted, or while one is pending: a
    /// fresh lease shows nothing, and so does one whose draw was dropped (its pixels are
    /// undefined, perhaps an earlier lessee's).
    #[test]
    fn an_image_shows_contents_once_drawn_or_while_its_draw_is_pending() {
        let a = Fake::layer("a");
        let mut pending = PendingOffscreen::default();
        assert!(!pending.shows_contents(&a), "a fresh lease");
        pending
            .queue(&a, vec![solid()], Phase::Layer)
            .expect("queued");
        assert!(pending.shows_contents(&a), "its draw is pending");
        let failed: Result<bool, &str> = pending.record(Phase::Layer, |_, _| Err("no"));
        assert_eq!(failed, Err("no"));
        assert!(!pending.shows_contents(&a), "its draw was dropped");

        pending
            .queue(&a, vec![solid()], Phase::Layer)
            .expect("queued");
        assert_eq!(recorded(&mut pending), ["a"]);
        pending.settle(&Ok::<_, SubmitError>(()));
        assert!(pending.is_empty());
        assert!(pending.shows_contents(&a), "drawn");
    }

    /// A draw that cannot be recorded is dropped with its error; the others stay pending
    /// for the next submission, which records them. The dropped draw is told once.
    #[test]
    fn a_draw_that_cannot_be_recorded_is_dropped_alone() {
        let (a, b) = (Fake::layer("a"), Fake::layer("b"));
        let mut pending = PendingOffscreen::default();
        let bad = pending
            .queue(&a, vec![solid()], Phase::Layer)
            .expect("queued");
        let good = pending
            .queue(&b, vec![solid()], Phase::Layer)
            .expect("queued");
        let failed = pending.record(Phase::Layer, |target, _| {
            if target.name() == "a" {
                Err("refused")
            } else {
                Ok(())
            }
        });
        assert_eq!(failed, Err("refused"));
        assert!(!pending.is_pending(bad));
        assert!(pending.is_pending(good));
        assert_eq!(pending.take_dropped(), [bad]);
        assert!(pending.take_dropped().is_empty(), "told once");
        assert_eq!(recorded(&mut pending), ["b"]);
    }

    /// A draw that cannot be recorded takes with it the draws that sample its target,
    /// directly or through others: without it they would read undefined or stale pixels.
    #[test]
    fn a_failed_draw_takes_the_draws_that_sample_it_with_it() {
        let (a, b, c, d) = (
            Fake::layer("a"),
            Fake::layer("b"),
            Fake::layer("c"),
            Fake::layer("d"),
        );
        let mut pending = PendingOffscreen::default();
        let on_c = pending
            .queue(&c, vec![sample(&b)], Phase::Layer)
            .expect("c samples b");
        let on_b = pending
            .queue(&b, vec![sample(&a)], Phase::Layer)
            .expect("b samples a");
        let on_a = pending
            .queue(&a, vec![solid()], Phase::Layer)
            .expect("queued");
        let on_d = pending
            .queue(&d, vec![solid()], Phase::Layer)
            .expect("queued");
        let failed = pending.record(Phase::Layer, |target, _| {
            if target.name() == "a" {
                Err("refused")
            } else {
                Ok(())
            }
        });
        assert_eq!(failed, Err("refused"));
        assert!(!pending.is_pending(on_a));
        assert!(!pending.is_pending(on_b), "b samples a");
        assert!(!pending.is_pending(on_c), "c samples b, which samples a");
        assert!(pending.is_pending(on_d));
        let mut dropped = pending.take_dropped();
        dropped.sort_by_key(|d| d.0);
        let mut want = vec![on_a, on_b, on_c];
        want.sort_by_key(|d| d.0);
        assert_eq!(dropped, want);
        assert_eq!(recorded(&mut pending), ["d"]);
    }

    #[test]
    fn draws_have_distinct_ids() {
        let a = Fake::layer("a");
        let mut pending = PendingOffscreen::default();
        let ids: Vec<OffscreenDraw> = (0..3)
            .map(|_| {
                pending
                    .queue(&a, vec![solid()], Phase::Layer)
                    .expect("queued")
            })
            .collect();
        assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2]);
    }

    /// A submission records the snapshots apart from the layers (before its uploads, the
    /// layers after them); a layer may sample a snapshot, recorded earlier in the same
    /// submission.
    #[test]
    fn snapshots_are_recorded_apart_from_the_layers() {
        let (shot, layer, client) = (Fake::layer("s"), Fake::layer("l"), Fake::client("shm"));
        let mut pending = PendingOffscreen::default();
        pending
            .queue(&layer, vec![sample(&shot)], Phase::Layer)
            .expect("a layer sampling the snapshot");
        pending
            .queue(&shot, vec![sample(&client)], Phase::Snapshot)
            .expect("a snapshot of a client's texture");
        assert_eq!(recorded_in(&mut pending, Phase::Snapshot), ["s"]);
        assert_eq!(recorded_in(&mut pending, Phase::Layer), ["l"]);
    }

    /// A snapshot samples no offscreen image: it is recorded before the layers of its
    /// submission, so it would copy an earlier submission's pixels, or undefined ones.
    #[test]
    fn a_snapshot_of_an_offscreen_image_is_refused() {
        let (shot, layer) = (Fake::layer("s"), Fake::layer("l"));
        let mut pending = PendingOffscreen::default();
        assert!(matches!(
            pending.queue(&shot, vec![sample(&layer)], Phase::Snapshot),
            Err(RenderError::SnapshotOfOffscreen)
        ));
        assert!(pending.is_empty());
    }

    /// A layer sampling a snapshot that cannot be recorded goes with it, across the phases.
    #[test]
    fn a_failed_snapshot_takes_the_layers_that_sample_it_with_it() {
        let (shot, layer, other) = (Fake::layer("s"), Fake::layer("l"), Fake::layer("o"));
        let mut pending = PendingOffscreen::default();
        let on_shot = pending
            .queue(&shot, vec![solid()], Phase::Snapshot)
            .expect("queued");
        let on_layer = pending
            .queue(&layer, vec![sample(&shot)], Phase::Layer)
            .expect("queued");
        pending
            .queue(&other, vec![solid()], Phase::Layer)
            .expect("queued");
        let failed = pending.record(Phase::Snapshot, |_, _| Err("refused"));
        assert_eq!(failed, Err("refused"));
        assert!(!pending.is_pending(on_shot));
        assert!(!pending.is_pending(on_layer));
        assert_eq!(pending.take_dropped().len(), 2);
        assert_eq!(recorded(&mut pending), ["o"]);
    }

    /// Cancelling a phase takes its draws (and those that sample them: see
    /// `a_cancelled_draw_takes_the_draws_that_sample_it_with_it`), and returns them: the lock
    /// cancels the snapshots; the layers that sample none stay pending.
    #[test]
    fn cancelling_a_phase_takes_its_draws_only() {
        let (a, b, layer) = (Fake::layer("a"), Fake::layer("b"), Fake::layer("l"));
        let client = Fake::client("shm");
        let mut pending = PendingOffscreen::default();
        let on_a = pending
            .queue(&a, vec![sample(&client)], Phase::Snapshot)
            .expect("queued");
        let on_layer = pending
            .queue(&layer, vec![solid()], Phase::Layer)
            .expect("queued");
        let on_b = pending
            .queue(&b, vec![sample(&client)], Phase::Snapshot)
            .expect("queued");
        assert_eq!(pending.cancel_phase(Phase::Snapshot), [on_a, on_b]);
        assert!(!pending.is_pending(on_a) && !pending.is_pending(on_b));
        assert!(pending.is_pending(on_layer));
        assert!(pending.cancel_phase(Phase::Snapshot).is_empty());
        assert!(pending.take_dropped().is_empty(), "cancelled, not dropped");
        assert_eq!(recorded(&mut pending), ["l"]);
    }

    /// A cancelled draw takes with it the draws that sample its image, directly or through
    /// others (Q1-2: they would read undefined or stale pixels), across the phases, as a
    /// failed one does; those are dropped and told, the cancelled draw is not (its owner
    /// cancelled it). A draw that samples none of them stays.
    #[test]
    fn a_cancelled_draw_takes_the_draws_that_sample_it_with_it() {
        let client = Fake::client("shm");
        for by_phase in [false, true] {
            let (shot, layer, outer, thumb, other) = (
                Fake::layer("s"),
                Fake::layer("l"),
                Fake::layer("l2"),
                Fake::layer("t"),
                Fake::layer("u"),
            );
            let mut pending = PendingOffscreen::default();
            let on_shot = pending
                .queue(&shot, vec![sample(&client)], Phase::Snapshot)
                .expect("queued");
            let on_layer = pending
                .queue(&layer, vec![sample(&shot)], Phase::Layer)
                .expect("l samples s");
            let on_outer = pending
                .queue(&outer, vec![sample(&layer)], Phase::Layer)
                .expect("l2 samples l");
            let on_thumb = pending
                .queue(&thumb, vec![sample(&outer)], Phase::Thumbnail)
                .expect("t samples l2");
            let on_other = pending
                .queue(&other, vec![sample(&client)], Phase::Layer)
                .expect("queued");
            if by_phase {
                assert_eq!(pending.cancel_phase(Phase::Snapshot), [on_shot]);
            } else {
                assert!(pending.cancel(on_shot));
            }
            for (draw, name) in [
                (on_shot, "s"),
                (on_layer, "l"),
                (on_outer, "l2"),
                (on_thumb, "t"),
            ] {
                assert!(!pending.is_pending(draw), "{name} ({by_phase})");
            }
            assert!(pending.is_pending(on_other));
            let mut dropped = pending.take_dropped();
            dropped.sort_by_key(|d| d.0);
            assert_eq!(dropped, [on_layer, on_outer, on_thumb], "{by_phase}");
            assert!(recorded_in(&mut pending, Phase::Snapshot).is_empty());
            assert_eq!(recorded(&mut pending), ["u"]);
            assert!(recorded_in(&mut pending, Phase::Thumbnail).is_empty());
        }
    }

    /// Thumbnails are recorded in a phase of their own, after the layers they sample (m4-plan
    /// E9: a window's mipmapped copy of its raw layer), and a thumbnail sampling a layer whose
    /// draw cannot be recorded goes with it.
    #[test]
    fn thumbnails_are_recorded_after_the_layers() {
        let (layer, thumb, other) = (Fake::layer("l"), Fake::layer("t"), Fake::layer("o"));
        let mut pending = PendingOffscreen::default();
        let on_thumb = pending
            .queue(&thumb, vec![sample(&layer)], Phase::Thumbnail)
            .expect("a thumbnail of the layer");
        let on_layer = pending
            .queue(&layer, vec![solid()], Phase::Layer)
            .expect("the layer");
        assert_eq!(recorded_in(&mut pending, Phase::Layer), ["l"]);
        assert_eq!(recorded_in(&mut pending, Phase::Thumbnail), ["t"]);

        pending
            .queue(&other, vec![solid()], Phase::Layer)
            .expect("another layer");
        let failed = pending.record(Phase::Layer, |target, _| {
            if target.name() == "l" {
                Err("refused")
            } else {
                Ok(())
            }
        });
        assert_eq!(failed, Err("refused"));
        assert!(!pending.is_pending(on_layer));
        assert!(!pending.is_pending(on_thumb), "it samples the layer");
        assert!(recorded_in(&mut pending, Phase::Thumbnail).is_empty());
    }
}
