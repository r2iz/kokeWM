// SPDX-License-Identifier: GPL-3.0-or-later
//! The offscreen images of the renderer's generation as the app sees them (ADR-005's M4
//! addendum, 3; ADR-003's, 3 and 5): handles of the renderer's texture table, whose images
//! koke-render's pool hands out and takes back once every handle is gone; and the client
//! buffers their pending draws read, held from the draw's queueing until a submission
//! records it, then handed to the app with that submission's point.
//!
//! Everything here goes with the renderer: a device rebuild drops it once the old device's
//! work is proven done (ADR-021), and the handles that outlive it resolve in no later
//! renderer.
use koke_gpu::GpuError;
use koke_render::OffscreenKind;
use koke_resource::census::{Census, CensusKey, Tracked};
use koke_resource::pool::{TrimReason, size_class};
use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::utils::Buffer as ClientBuffer;
use smithay::utils::{Buffer, Size};

use super::VkRenderer;
use crate::geom_bridge::buffer_size_from_smithay;
use crate::vk_smithay::error::VkSmithayError;
use crate::vk_smithay::texture::VkTexture;

/// The client buffers that pending offscreen draws read (one per buffer and draw): held
/// until a submission records the draw, owned by clients (zero once they are gone).
pub(crate) const OFFSCREEN_PENDING: CensusKey = CensusKey::new("vk_smithay.offscreen_pending");

/// The bytes of one pixel of a layer's image (FP16 RGBA, koke-render's layers and snapshots).
const LAYER_PIXEL_BYTES: u64 = 8;

/// The bytes the offscreen pool counts for a layer's image of `width` by `height` pixels: its
/// size class's FP16 pixels (what a window shot's layer, or a live stream's, takes of the pool:
/// judgment-log 149.8).
pub(crate) fn layer_class_bytes(width: i32, height: i32) -> u64 {
    let class = |px: i32| {
        u32::try_from(px)
            .ok()
            .and_then(size_class)
            .map_or(0, u64::from)
    };
    class(width)
        .saturating_mul(class(height))
        .saturating_mul(LAYER_PIXEL_BYTES)
}

/// An offscreen image of the renderer's generation: a layer or a snapshot. A handle of the
/// renderer's texture table that holds no GPU object (a [`VkTexture`] of the image's size
/// class, which Smithay's elements sample), with what it was leased for. Once every clone
/// is dropped, the next sweep gives the image back to the pool.
#[derive(Clone, Debug)]
pub(crate) struct OffscreenImage {
    texture: VkTexture,
    kind: OffscreenKind,
    size: Size<i32, Buffer>,
}

impl OffscreenImage {
    /// The texture: the whole image, of its size class.
    pub(crate) fn texture(&self) -> &VkTexture {
        &self.texture
    }

    /// What it was leased as.
    pub(crate) fn kind(&self) -> OffscreenKind {
        self.kind
    }

    /// The size asked for: the part of the image its contents fill, at its origin.
    pub(crate) fn size(&self) -> Size<i32, Buffer> {
        self.size
    }

    /// The bytes the offscreen pool counts for it ([`layer_class_bytes`] of its size class).
    pub(crate) fn class_bytes(&self) -> u64 {
        let class = self.texture.info().size;
        layer_class_bytes(class.w, class.h)
    }

    /// The same image for contents of `size`, if that is of its size class (the pool would
    /// lease an image of the same size for it); `None` otherwise.
    pub(crate) fn resized(&self, size: Size<i32, Buffer>) -> Option<Self> {
        let class = self.texture.info().size;
        let fits = |px: i32, class_px: i32| {
            u32::try_from(px)
                .ok()
                .and_then(size_class)
                .is_some_and(|c| i32::try_from(c) == Ok(class_px))
        };
        (fits(size.w, class.w) && fits(size.h, class.h)).then(|| Self {
            texture: self.texture.clone(),
            kind: self.kind,
            size,
        })
    }
}

/// The inputs (client buffers, `B`) of the pending offscreen draws, by draw (`D`, the
/// renderer's [`OffscreenDraw`](koke_render::OffscreenDraw)), and those of the draws submissions recorded, with the
/// point to hold them until.
#[derive(Debug)]
pub(crate) struct OffscreenInputs<D, B> {
    pending: Vec<Pending<D, B>>,
    recorded: Vec<(GpuPoint, Vec<B>)>,
}

#[derive(Debug)]
struct Pending<D, B> {
    draw: D,
    buffers: Vec<(B, Tracked)>,
}

impl<D, B> Default for OffscreenInputs<D, B> {
    fn default() -> Self {
        Self {
            pending: Vec::new(),
            recorded: Vec::new(),
        }
    }
}

impl<D: Copy + PartialEq, B> OffscreenInputs<D, B> {
    /// Holds `buffers`, which the pending draw `draw` reads, counted in `census`.
    pub(crate) fn hold(&mut self, draw: D, buffers: Vec<B>, census: &Census) {
        let buffers = buffers
            .into_iter()
            .map(|b| (b, census.track(OFFSCREEN_PENDING)))
            .collect();
        self.pending.push(Pending { draw, buffers });
    }

    /// Lets go of the buffers of `draw`, which no submission will record.
    pub(crate) fn cancel(&mut self, draw: D) {
        self.pending.retain(|p| p.draw != draw);
    }

    /// Holds `buffers` for the pending draw `draw`, which replaced the pending draw
    /// `replaced`: no submission will record that one, so its buffers are let go at once.
    pub(crate) fn replace(&mut self, replaced: D, draw: D, buffers: Vec<B>, census: &Census) {
        self.cancel(replaced);
        self.hold(draw, buffers, census);
    }

    /// Lets go of every pending draw's buffers (their draws are all cancelled).
    pub(crate) fn cancel_all(&mut self) {
        self.pending.clear();
    }

    /// The buffers of the draws that are no longer pending (`is_pending`) were recorded by
    /// the submissions up to `point`, if by any: they are held until it.
    pub(crate) fn settle(&mut self, is_pending: impl Fn(D) -> bool, point: GpuPoint) {
        let (still, done): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|p| is_pending(p.draw));
        self.pending = still;
        let buffers: Vec<B> = done
            .into_iter()
            .flat_map(|p| p.buffers)
            .map(|(b, _)| b)
            .collect();
        if !buffers.is_empty() {
            self.recorded.push((point, buffers));
        }
    }

    /// The buffers of recorded draws with their points, since the last call.
    pub(crate) fn take_recorded(&mut self) -> Vec<(GpuPoint, Vec<B>)> {
        std::mem::take(&mut self.recorded)
    }
}

impl VkRenderer {
    /// An offscreen image for `kind` of at least `size`, from koke-render's pool: a handle of
    /// this renderer's table. Its pixels are undefined until a draw of it is recorded
    /// (a layer's through [`VkRenderer::layer_view`]).
    pub(crate) fn create_offscreen(
        &mut self,
        kind: OffscreenKind,
        size: Size<i32, Buffer>,
    ) -> Result<OffscreenImage, VkSmithayError> {
        let koke_size = buffer_size_from_smithay(size).map_err(|_| VkSmithayError::InvalidSize)?;
        let texture = self.renderer.lease_offscreen(kind, koke_size)?;
        self.offscreen_leases = self.offscreen_leases.wrapping_add(1);
        let texture = self.keep(texture, Fourcc::Abgr16161616f, false);
        Ok(OffscreenImage {
            texture,
            kind,
            size,
        })
    }

    /// How many offscreen images [`Self::create_offscreen`] leased, wrapping: what a caller's
    /// work leased is the difference across it.
    pub(crate) fn offscreen_leases(&self) -> usize {
        self.offscreen_leases
    }

    /// Queues the whole redraw of the layer `image` by `ops` on koke-render (replacing a
    /// pending draw of it, whose client buffers are then let go), holding `inputs`, the
    /// client buffers it reads, until a submission records it.
    pub(super) fn queue_layer_draw(
        &mut self,
        image: &OffscreenImage,
        ops: Vec<koke_render::ops::DrawOp<koke_render::Texture>>,
        inputs: Vec<ClientBuffer>,
    ) -> Result<koke_render::OffscreenDraw, VkSmithayError> {
        let target = self.textures.resolve(&image.texture)?;
        let replaced = self.renderer.pending_draw(target);
        let draw = self.renderer.draw_layer(target, ops)?;
        self.hold_inputs(replaced, draw, inputs);
        Ok(draw)
    }

    /// Queues the whole redraw of the snapshot `image` by `ops` on koke-render (ADR-003's M4
    /// addendum, 4: recorded at the start of the next submission, before its uploads),
    /// replacing a pending draw of it (whose client buffers are then let go), holding
    /// `inputs`, the client buffers it reads, until a submission records it. The ops sample
    /// the textures that surfaces were already imported to, never a new import (a seed
    /// imports nothing: an import's upload would come after the snapshot); those without
    /// contents are left out, and an offscreen image is refused
    /// (`koke_render::Renderer::draw_snapshot`).
    pub(crate) fn queue_snapshot_draw(
        &mut self,
        image: &OffscreenImage,
        ops: Vec<koke_render::ops::DrawOp<koke_render::Texture>>,
        inputs: Vec<ClientBuffer>,
    ) -> Result<koke_render::OffscreenDraw, VkSmithayError> {
        if image.kind != OffscreenKind::Snapshot {
            return Err(VkSmithayError::NotASnapshot);
        }
        let target = self.textures.resolve(&image.texture)?;
        let replaced = self.renderer.pending_draw(target);
        let draw = self.renderer.draw_snapshot(target, ops)?;
        self.hold_inputs(replaced, draw, inputs);
        Ok(draw)
    }

    /// Holds `inputs` for the pending draw `draw`, letting go of those of `replaced`.
    fn hold_inputs(
        &mut self,
        replaced: Option<koke_render::OffscreenDraw>,
        draw: koke_render::OffscreenDraw,
        inputs: Vec<ClientBuffer>,
    ) {
        let census = self.gpu().census().clone();
        match replaced {
            Some(replaced) => self
                .offscreen_inputs
                .replace(replaced, draw, inputs, &census),
            None => self.offscreen_inputs.hold(draw, inputs, &census),
        }
    }

    /// Cancels the pending draw of `image`, and lets go of the client buffers it read:
    /// false if it had none (no draw pending, or an image of another renderer).
    pub(crate) fn cancel_offscreen(&mut self, image: &OffscreenImage) -> bool {
        let Ok(target) = self.textures.resolve(&image.texture) else {
            return false;
        };
        let Some(draw) = self.renderer.pending_draw(target) else {
            return false;
        };
        self.renderer.cancel_draw(draw);
        self.offscreen_inputs.cancel(draw);
        true
    }

    /// Cancels every pending offscreen draw and lets go of the client buffers they read
    /// (the exit, once no submission will come).
    pub(crate) fn cancel_offscreen_draws(&mut self) {
        self.renderer.cancel_draws();
        self.offscreen_inputs.cancel_all();
    }

    /// True if `image` is an image of this renderer's generation.
    pub(crate) fn holds(&self, image: &OffscreenImage) -> bool {
        self.textures.resolve(&image.texture).is_ok()
    }

    /// The draws koke-render dropped since the last call (`Renderer::take_dropped_draws`):
    /// their images show nothing new, so their owners draw them again.
    pub(crate) fn take_dropped_draws(&mut self) -> Vec<koke_render::OffscreenDraw> {
        self.renderer.take_dropped_draws()
    }

    /// The client buffers of the offscreen draws that submissions recorded (or that a
    /// failed recording dropped, with the draws sampling theirs) since the last call,
    /// with the point to hold each until (ADR-003's M4 addendum, 5): the device's
    /// latest submission when called, which is the recording one when the app calls this
    /// after each submission (a frame, a capture-only encode, a flush), and a later one
    /// otherwise (holding longer, never shorter).
    pub(crate) fn take_submitted_inputs(&mut self) -> Vec<(GpuPoint, Vec<ClientBuffer>)> {
        let renderer = &self.renderer;
        self.offscreen_inputs.settle(
            |draw| renderer.is_draw_pending(draw),
            renderer.gpu().last_submitted(),
        );
        self.offscreen_inputs.take_recorded()
    }

    /// The pool's maintenance at `now`: the images given back that nothing uses become idle,
    /// and those idle for two seconds are let go, then idle ones oldest first while over
    /// the budget.
    pub(crate) fn maintain_offscreen(&mut self, now: MonoTime) -> Result<(), GpuError> {
        self.renderer.maintain_offscreen(now)
    }

    /// Lets go of the pool's idle images at once (and of the returning ones once done), for
    /// `reason`.
    #[cfg_attr(
        not(all(test, feature = "gpu-tests")),
        expect(
            dead_code,
            reason = "M4 G5: the triggers (DPMS off, VT switch away, suspend, memory pressure) are not wired yet"
        )
    )]
    pub(crate) fn trim_offscreen(&mut self, reason: TrimReason) {
        self.renderer.trim_offscreen(reason);
    }

    /// How many images the pool holds that are not leased.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn offscreen_stats(&self) -> koke_render::OffscreenStats {
        self.renderer.offscreen_stats()
    }

    /// The pool's bytes in use (leased and returning) and its budget: what a lease must fit
    /// beside.
    pub(crate) fn offscreen_use(&self) -> koke_render::OffscreenUse {
        self.renderer.offscreen_use()
    }

    /// How many returned images the pool's maintenances took in since the last call: the
    /// room that came back, which an overview the pool refused waits for
    /// (`app::runtime::maintain_offscreen`).
    pub(crate) fn take_offscreen_returned(&mut self) -> usize {
        self.renderer.take_offscreen_returned()
    }
}

#[cfg(all(test, feature = "gpu-tests"))]
impl VkRenderer {
    /// True if `image` resolves in this renderer's table (tests only).
    pub(crate) fn owns(&self, image: &OffscreenImage) -> bool {
        self.holds(image)
    }

    /// The pending draw of `image`, if there is one (tests only).
    pub(crate) fn pending_draw_of(
        &self,
        image: &OffscreenImage,
    ) -> Option<koke_render::OffscreenDraw> {
        let texture = self.textures.resolve(&image.texture).ok()?;
        self.renderer.pending_draw(texture)
    }
}

#[cfg(test)]
mod tests {
    use koke_render::OffscreenKind;
    use koke_resource::census::Census;
    use koke_resource::retire::GpuPoint;

    use super::{OFFSCREEN_PENDING, OffscreenInputs};

    /// Two pending draws, by id.
    fn draws() -> (u32, u32) {
        (1, 2)
    }

    /// The inputs of a pending draw are held, and counted, until the draw is no longer
    /// pending; then they are handed over once, with the point given.
    #[test]
    fn inputs_are_held_until_their_draw_is_recorded() {
        let census = Census::default();
        let (a, b) = draws();
        let mut inputs = OffscreenInputs::default();
        inputs.hold(a, vec!["a1", "a2"], &census);
        inputs.hold(b, vec!["b1"], &census);
        assert_eq!(census.snapshot().count(OFFSCREEN_PENDING), 3);

        inputs.settle(|_| true, GpuPoint::new(4));
        assert!(inputs.take_recorded().is_empty(), "both still pending");
        inputs.settle(|d| d == b, GpuPoint::new(5));
        assert_eq!(
            inputs.take_recorded(),
            [(GpuPoint::new(5), vec!["a1", "a2"])]
        );
        assert!(inputs.take_recorded().is_empty(), "handed over once");
        assert_eq!(census.snapshot().count(OFFSCREEN_PENDING), 1);

        inputs.settle(|_| false, GpuPoint::new(6));
        assert_eq!(inputs.take_recorded(), [(GpuPoint::new(6), vec!["b1"])]);
        assert_eq!(census.snapshot().count(OFFSCREEN_PENDING), 0);
    }

    /// A cancelled draw's inputs are let go at once: no submission reads them.
    #[test]
    fn a_cancelled_draws_inputs_are_let_go() {
        let census = Census::default();
        let (a, b) = draws();
        let mut inputs = OffscreenInputs::default();
        inputs.hold(a, vec!["a"], &census);
        inputs.hold(b, vec!["b"], &census);
        inputs.cancel(a);
        assert_eq!(census.snapshot().count(OFFSCREEN_PENDING), 1);
        inputs.settle(|_| false, GpuPoint::new(2));
        assert_eq!(inputs.take_recorded(), [(GpuPoint::new(2), vec!["b"])]);
    }

    /// A pending draw replaced by another (of the same image) is recorded by no submission:
    /// its buffers are let go at once, and only the new draw's are handed over.
    #[test]
    fn a_replaced_draws_inputs_are_let_go() {
        let census = Census::default();
        let (a, b) = draws();
        let mut inputs = OffscreenInputs::default();
        inputs.hold(a, vec!["old"], &census);
        inputs.replace(a, b, vec!["new1", "new2"], &census);
        assert_eq!(census.snapshot().count(OFFSCREEN_PENDING), 2);
        inputs.settle(|_| false, GpuPoint::new(3));
        assert_eq!(
            inputs.take_recorded(),
            [(GpuPoint::new(3), vec!["new1", "new2"])]
        );
    }

    /// Cancelling every pending draw lets go of all their buffers.
    #[test]
    fn cancelling_all_lets_go_of_every_pending_input() {
        let census = Census::default();
        let (a, b) = draws();
        let mut inputs = OffscreenInputs::default();
        inputs.hold(a, vec!["a"], &census);
        inputs.hold(b, vec!["b"], &census);
        inputs.cancel_all();
        assert_eq!(census.snapshot().count(OFFSCREEN_PENDING), 0);
        inputs.settle(|_| false, GpuPoint::new(2));
        assert!(inputs.take_recorded().is_empty());
    }

    /// A draw with no inputs hands nothing over.
    #[test]
    fn a_draw_without_inputs_hands_nothing_over() {
        let census = Census::default();
        let (a, _) = draws();
        let mut inputs = OffscreenInputs::<u32, &str>::default();
        inputs.hold(a, Vec::new(), &census);
        inputs.settle(|_| false, GpuPoint::new(1));
        assert!(inputs.take_recorded().is_empty());
        let _ = OffscreenKind::Layer;
    }
}
