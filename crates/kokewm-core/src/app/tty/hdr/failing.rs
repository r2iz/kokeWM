// SPDX-License-Identifier: GPL-3.0-or-later
//! Refusals injected around the output's scanout chain (M1b 4.5): the first frame of a
//! switch and its retry, for `--debug-fail-hdr-first-frame`. The output layer carries no
//! debug flag: [`Failing`] wraps the chain the app makes, and refuses what its [`Faults`]
//! say before the call reaches the chain. (The tests inject the other steps' failures into
//! the testkit's fakes.)

use std::cell::Cell;
use std::rc::Rc;

use smithay::backend::allocator::Format;
use smithay::backend::renderer::element::RenderElement;
use smithay::output::Output;

use crate::output::drm::{DrawnFrame, Queued, ScanoutChain, ScanoutDepth, ScanoutError};
use crate::output::vrr::{ModesetVrr, VrrTry};
use crate::output::{PlaneFlags, PresentRenderer};

/// The refusals to come, shared by the decorator and whoever arms them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Faults(Rc<Cell<u32>>);

impl Faults {
    /// No refusal armed.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// The chain's next `n` commits of a frame are refused, as KMS refuses a commit.
    pub(crate) fn refuse_queues(&self, n: u32) {
        self.0.set(n);
    }

    /// Whether a refusal is due; it is then spent.
    fn spend(&self) -> bool {
        let left = self.0.get();
        if left == 0 {
            return false;
        }
        self.0.set(left - 1);
        true
    }
}

/// A scanout chain that refuses the commits its [`Faults`] say, and otherwise passes every
/// call on.
#[derive(Debug)]
pub(crate) struct Failing<C> {
    inner: C,
    faults: Faults,
}

impl<C> Failing<C> {
    /// `inner`, refusing what `faults` say.
    pub(crate) fn new(inner: C, faults: Faults) -> Self {
        Self { inner, faults }
    }

    /// The wrapped chain, for tests that inspect or script a fake.
    #[cfg(test)]
    pub(crate) fn inner_mut(&mut self) -> &mut C {
        &mut self.inner
    }
}

impl<C: ScanoutChain> ScanoutChain for Failing<C> {
    fn draw<R, E>(
        &mut self,
        r: &mut R,
        elements: &[E],
        flags: PlaneFlags,
    ) -> Result<DrawnFrame, ScanoutError>
    where
        R: PresentRenderer,
        R::TextureId: Clone + 'static,
        R::Error: Send + Sync + 'static,
        E: RenderElement<R>,
    {
        self.inner.draw(r, elements, flags)
    }

    /// An injected refusal leaves the drawn frame unqueued, as KMS refusing the commit does.
    fn queue(&mut self) -> Result<Queued, ScanoutError> {
        if self.faults.spend() {
            return Err(ScanoutError::Kms(
                "an injected refusal of the commit".into(),
            ));
        }
        self.inner.queue()
    }

    fn supports_async_page_flip(&self) -> bool {
        self.inner.supports_async_page_flip()
    }

    fn prefer_async_formats(&mut self, enabled: bool) {
        self.inner.prefer_async_formats(enabled);
    }

    fn primary_allows_async(&self) -> bool {
        self.inner.primary_allows_async()
    }

    fn queue_with_async(&mut self, request_async: bool) -> Result<(Queued, bool), ScanoutError> {
        if self.faults.spend() {
            return Err(ScanoutError::Kms(
                "an injected refusal of the commit".into(),
            ));
        }
        self.inner.queue_with_async(request_async)
    }

    fn repeat_current(&mut self) -> Result<bool, ScanoutError> {
        self.inner.repeat_current()
    }

    fn flipped(&mut self) -> Result<bool, ScanoutError> {
        self.inner.flipped()
    }

    fn forget_contents(&mut self) {
        self.inner.forget_contents();
    }

    fn resume(&mut self) -> Result<(), ScanoutError> {
        self.inner.resume()
    }

    fn turn_off(&mut self) -> Result<(), ScanoutError> {
        self.inner.turn_off()
    }

    fn abandon_flip(&mut self) -> Result<(), ScanoutError> {
        self.inner.abandon_flip()
    }

    fn set_format(&mut self, depth: ScanoutDepth) -> Result<(), ScanoutError> {
        self.inner.set_format(depth)
    }

    fn depth(&self) -> ScanoutDepth {
        self.inner.depth()
    }

    fn swapchain_format(&self) -> Option<Format> {
        self.inner.swapchain_format()
    }

    fn hdr_cursor_verified(&self) -> bool {
        self.inner.hdr_cursor_verified()
    }

    fn cursor_plane(&self) -> Option<koke_geom::Size<i32, koke_geom::OutputPhysical>> {
        self.inner.cursor_plane()
    }

    fn follow(&mut self, output: &Output) {
        self.inner.follow(output);
    }

    fn follows(&self, output: &Output) -> bool {
        self.inner.follows(output)
    }

    fn try_vrr(&mut self, on: bool) -> Result<VrrTry, ScanoutError> {
        self.inner.try_vrr(on)
    }

    fn next_vrr(&self) -> bool {
        self.inner.next_vrr()
    }

    fn vrr_change_pending(&self) -> bool {
        self.inner.vrr_change_pending()
    }

    fn vrr_in_modeset(&mut self, on: bool) -> Result<ModesetVrr, ScanoutError> {
        self.inner.vrr_in_modeset(on)
    }
}

#[cfg(test)]
mod tests {
    use super::Faults;

    #[test]
    fn refusals_are_spent_once_each() {
        let faults = Faults::new();
        assert!(!faults.spend(), "none armed");
        faults.refuse_queues(2);
        assert!(faults.spend());
        assert!(faults.spend());
        assert!(!faults.spend(), "two refusals only");
        assert!(!faults.spend());
    }

    #[test]
    fn whoever_arms_them_shares_the_faults_with_the_chain() {
        let faults = Faults::new();
        let armed = faults.clone();
        armed.refuse_queues(1);
        assert!(faults.spend());
        assert!(!armed.spend());
    }
}
