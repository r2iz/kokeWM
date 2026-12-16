// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg configure/ack reducer: an ack rides on the commit whose logical size matches the configure.
//!
//! Mirrors the plan's `WindowState` rules (m1a-plan.md "configure と ack"):
//! pending configures are kept in arrival order with their logical size resolved on arrival,
//! matching is by logical size (never by buffer pixels), the first buffer commit always acks the
//! newest serial, and acking serial `s` drops every configure that arrived up to and including `s`.

use std::collections::VecDeque;

/// Logical (surface-local) size in the host's coordinate space.
pub type Logical = (i32, i32);

#[derive(Debug)]
pub struct AckQueue {
    pending: VecDeque<(u32, Logical)>,
    target: Logical,
    surface: Option<Logical>,
    configured: bool,
}

impl AckQueue {
    pub fn new(initial: Logical) -> Self {
        Self {
            pending: VecDeque::new(),
            target: initial,
            surface: None,
            configured: false,
        }
    }

    /// Queues an `xdg_surface.configure`; a zero edge keeps the previous size. Returns the new target.
    pub fn on_configure(&mut self, serial: u32, w: i32, h: i32) -> Logical {
        let size = (
            if w > 0 { w } else { self.target.0 },
            if h > 0 { h } else { self.target.1 },
        );
        self.target = size;
        self.configured = true;
        self.pending.push_back((serial, size));
        size
    }

    /// Logical size the next buffer should cover (the viewport destination).
    pub fn target(&self) -> Logical {
        self.target
    }

    pub fn configured(&self) -> bool {
        self.configured
    }

    /// Serial to ack in a buffer commit whose viewport destination is `dst`.
    pub fn plan_commit(&self, dst: Logical) -> Option<u32> {
        if self.surface.is_none() {
            return self.pending.back().map(|p| p.0);
        }
        self.latest_matching(dst)
    }

    /// Serial of a state-only configure that a bufferless commit may ack.
    pub fn bufferless_ack(&self) -> Option<u32> {
        self.surface.and_then(|s| self.latest_matching(s))
    }

    pub fn committed(&mut self, dst: Logical, ack: Option<u32>) {
        self.surface = Some(dst);
        self.settle(ack);
    }

    pub fn bufferless_committed(&mut self, ack: Option<u32>) {
        self.settle(ack);
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    fn latest_matching(&self, size: Logical) -> Option<u32> {
        self.pending.iter().rev().find(|p| p.1 == size).map(|p| p.0)
    }

    fn settle(&mut self, ack: Option<u32>) {
        let Some(s) = ack else { return };
        let pos = self
            .pending
            .iter()
            .position(|p| p.0 == s)
            .expect("acked serial must be pending");
        self.pending.drain(..=pos);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_buffer_commit_acks_newest_serial_even_if_size_differs() {
        let mut q = AckQueue::new((1280, 800));
        assert_eq!(q.on_configure(3, 0, 0), (1280, 800));
        q.on_configure(4, 640, 480);
        assert_eq!(q.plan_commit((1280, 800)), Some(4));
    }

    #[test]
    fn zero_size_keeps_previous_target() {
        let mut q = AckQueue::new((1280, 800));
        q.on_configure(1, 1920, 1080);
        assert_eq!(q.on_configure(2, 0, 0), (1920, 1080));
    }

    #[test]
    fn no_bufferless_ack_before_first_buffer() {
        let mut q = AckQueue::new((1280, 800));
        q.on_configure(1, 0, 0);
        assert_eq!(q.bufferless_ack(), None);
    }

    #[test]
    fn state_only_configure_is_acked_without_buffer() {
        let mut q = AckQueue::new((1280, 800));
        q.on_configure(1, 0, 0);
        q.committed((1280, 800), q.plan_commit((1280, 800)));
        q.on_configure(2, 1280, 800);
        assert_eq!(q.bufferless_ack(), Some(2));
        q.bufferless_committed(Some(2));
        assert_eq!(q.pending_len(), 0);
    }

    #[test]
    fn resize_is_acked_by_the_buffer_of_that_size() {
        let mut q = AckQueue::new((1280, 800));
        q.on_configure(1, 0, 0);
        q.committed((1280, 800), q.plan_commit((1280, 800)));
        q.on_configure(2, 1920, 1080);
        assert_eq!(q.bufferless_ack(), None);
        assert_eq!(q.plan_commit((1920, 1080)), Some(2));
    }

    #[test]
    fn older_unmatched_serial_dropped_after_newer_ack() {
        let mut q = AckQueue::new((100, 100));
        q.on_configure(1, 0, 0);
        q.committed((100, 100), q.plan_commit((100, 100)));
        q.on_configure(10, 200, 200); // S1: B
        q.on_configure(11, 300, 300); // S2: C, acked with a C buffer
        let a = q.plan_commit((300, 300));
        assert_eq!(a, Some(11));
        q.committed((300, 300), a);
        q.on_configure(12, 200, 200); // S3: back to B, acked with a B buffer
        let a = q.plan_commit((200, 200));
        assert_eq!(a, Some(12));
        q.committed((200, 200), a);
        assert_eq!(q.bufferless_ack(), None);
        assert_eq!(q.pending_len(), 0);
    }

    #[test]
    fn several_configures_before_commit_ack_only_the_latest_match() {
        let mut q = AckQueue::new((100, 100));
        q.on_configure(1, 0, 0);
        q.committed((100, 100), q.plan_commit((100, 100)));
        q.on_configure(5, 150, 150);
        q.on_configure(6, 150, 150);
        q.on_configure(7, 150, 150);
        let a = q.plan_commit((150, 150));
        assert_eq!(a, Some(7));
        q.committed((150, 150), a);
        assert_eq!(q.pending_len(), 0);
    }
}
