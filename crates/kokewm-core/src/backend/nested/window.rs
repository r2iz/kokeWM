// SPDX-License-Identifier: GPL-3.0-or-later
//! The configure reducer: acks travel with the buffer of the acked size. Pure.
//!
//! Acking serial `s` drops every pending configure up to `s` in arrival order (wlroots
//! discards older configures and treats an ack of an unknown serial as fatal). Only
//! configures newer than the last acked one stay pending, so acked serials strictly increase
//! in arrival order and are always pending. Serials are compared by arrival order, never
//! numerically.

use std::collections::{HashSet, VecDeque};

use koke_geom::{OutputLogical, Scale120, Size};

use super::geometry::HostGeometry;
use super::{HostOutputKey, NestedWindowConfig};

/// The state of the host window: pending configures [(serial, logical size)] newer than the
/// last acked one, in arrival order; the surface's logical size (the destination of the last
/// committed buffer); and the entered outputs.
#[derive(Debug)]
pub(crate) struct WindowState {
    max_px: u32,
    geometry: HostGeometry,
    pending: VecDeque<(u32, Size<i32, OutputLogical>)>,
    /// `None` until the first buffer commit.
    surface: Option<Size<i32, OutputLogical>>,
    entered: HashSet<HostOutputKey>,
}

/// What the next buffer commit carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommitPlan {
    /// The configure serial to ack in the commit.
    pub(crate) ack: Option<u32>,
    /// The viewport destination, the host logical size.
    pub(crate) viewport_dst: Size<i32, OutputLogical>,
}

impl WindowState {
    /// A window of `cfg.initial` size with buffers of at most `max_px` pixels per edge.
    ///
    /// # Panics
    /// If `cfg.initial` is empty.
    pub(crate) fn new(cfg: &NestedWindowConfig, max_px: u32) -> Self {
        let geometry = HostGeometry::derive(cfg.initial, Scale120::ONE, max_px)
            .expect("the initial nested window size is not empty");
        Self {
            max_px,
            geometry,
            pending: VecDeque::new(),
            surface: None,
            entered: HashSet::new(),
        }
    }

    /// Queues a configure. Its logical size is fixed on arrival: a zero edge keeps the
    /// previous edge (the initial size before the first configure), and a size whose buffer
    /// cannot be derived keeps the previous size. Returns the new geometry if it changed.
    pub(crate) fn on_configure(&mut self, serial: u32, w: i32, h: i32) -> Option<HostGeometry> {
        let previous = self.geometry.host_logical;
        let edge =
            |configured: i32, previous: i32| if configured > 0 { configured } else { previous };
        let derived = Size::new(edge(w, previous.w()), edge(h, previous.h()))
            .ok()
            .and_then(|size| {
                HostGeometry::derive(size, self.geometry.host_scale, self.max_px).ok()
            });
        let changed = self.replace_geometry(derived);
        self.pending.push_back((serial, self.geometry.host_logical));
        changed
    }

    /// Records a preferred scale. A scale at which the buffer cannot be derived is ignored.
    /// Returns the new geometry if it changed.
    pub(crate) fn on_preferred_scale(&mut self, s: Scale120) -> Option<HostGeometry> {
        let derived = HostGeometry::derive(self.geometry.host_logical, s, self.max_px).ok();
        self.replace_geometry(derived)
    }

    /// The surface entered `o`.
    pub(crate) fn on_enter(&mut self, o: HostOutputKey) {
        self.entered.insert(o);
    }

    /// The surface left `o`.
    pub(crate) fn on_leave(&mut self, o: HostOutputKey) {
        self.entered.remove(&o);
    }

    /// True if the surface is on a bound host output.
    pub(crate) fn visible(&self) -> bool {
        !self.entered.is_empty()
    }

    /// The current geometry.
    pub(crate) fn current(&self) -> &HostGeometry {
        &self.geometry
    }

    /// The plan of the next buffer commit. No side effects. The viewport destination is
    /// `current().host_logical`; the ack is the latest pending configure whose logical size
    /// equals it. The first buffer commit always acks the latest serial.
    pub(crate) fn plan_commit(&self) -> CommitPlan {
        let viewport_dst = self.geometry.host_logical;
        let ack = match self.surface {
            None => self.pending.back().map(|&(serial, _)| serial),
            Some(_) => self.latest_pending_of_size(viewport_dst),
        };
        CommitPlan { ack, viewport_dst }
    }

    /// For a commit without a buffer: the latest pending configure whose logical size is
    /// the surface's current logical size (a state-only configure). `None` before the first
    /// buffer commit.
    pub(crate) fn bufferless_ack(&self) -> Option<u32> {
        self.surface
            .and_then(|size| self.latest_pending_of_size(size))
    }

    /// Call after sending a buffer commit: the surface's logical size becomes
    /// `plan.viewport_dst` and the ack is settled.
    pub(crate) fn committed(&mut self, plan: &CommitPlan) {
        self.surface = Some(plan.viewport_dst);
        self.settle(plan.ack);
    }

    /// Call after sending a commit without a buffer: the ack is settled.
    pub(crate) fn bufferless_committed(&mut self, ack: Option<u32>) {
        self.settle(ack);
    }

    fn replace_geometry(&mut self, derived: Option<HostGeometry>) -> Option<HostGeometry> {
        let geometry = derived.filter(|g| *g != self.geometry)?;
        self.geometry = geometry;
        Some(geometry)
    }

    fn latest_pending_of_size(&self, size: Size<i32, OutputLogical>) -> Option<u32> {
        self.pending
            .iter()
            .rev()
            .find(|&&(_, pending)| pending == size)
            .map(|&(serial, _)| serial)
    }

    fn settle(&mut self, ack: Option<u32>) {
        let Some(serial) = ack else { return };
        let Some(position) = self.pending.iter().position(|&(s, _)| s == serial) else {
            debug_assert!(false, "acked serial {serial} is not pending");
            return;
        };
        self.pending.drain(..=position);
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{OutputLogical, Scale120, Size};

    use super::*;

    const MAX: u32 = 8192;

    fn logical(w: i32, h: i32) -> Size<i32, OutputLogical> {
        Size::new(w, h).unwrap()
    }

    fn scale(wire: u32) -> Scale120 {
        Scale120::from_wire(wire).unwrap()
    }

    fn window(w: i32, h: i32) -> WindowState {
        let cfg = NestedWindowConfig {
            title: "kokeWM nested".into(),
            app_id: "kokewm-nested".into(),
            initial: logical(w, h),
            request_ssd: true,
        };
        WindowState::new(&cfg, MAX)
    }

    /// Commits a buffer with the planned ack; returns the ack.
    fn commit(win: &mut WindowState) -> Option<u32> {
        let plan = win.plan_commit();
        win.committed(&plan);
        plan.ack
    }

    /// A window whose first buffer (acking serial 1 at `w`x`h`) is committed.
    fn mapped(w: i32, h: i32) -> WindowState {
        let mut win = window(w, h);
        win.on_configure(1, 0, 0);
        assert_eq!(commit(&mut win), Some(1));
        win
    }

    #[test]
    fn zero_configure_keeps_default() {
        let mut win = window(1280, 800);
        assert_eq!(win.on_configure(1, 0, 0), None);
        assert_eq!(win.current().host_logical, logical(1280, 800));
        assert_eq!(win.plan_commit().viewport_dst, logical(1280, 800));

        let g = win.on_configure(2, 1920, 1080).unwrap();
        assert_eq!(g.host_logical, logical(1920, 1080));
        assert_eq!(win.on_configure(3, 0, 0), None);
        assert_eq!(win.current().host_logical, logical(1920, 1080));
        let g = win.on_configure(4, 0, 700).unwrap();
        assert_eq!(g.host_logical, logical(1920, 700));
    }

    #[test]
    fn scale_is_last_fractional_or_120() {
        let mut win = window(1280, 800);
        assert_eq!(win.current().host_scale, Scale120::ONE);
        assert_eq!(win.current().buffer_px, Size::new(1280, 800).unwrap());
        win.on_preferred_scale(scale(180));
        win.on_preferred_scale(scale(150));
        assert_eq!(win.current().host_scale, scale(150));
        assert_eq!(win.current().buffer_px, Size::new(1600, 1000).unwrap());
    }

    #[test]
    fn ack_only_when_logical_size_matches() {
        let mut win = mapped(1280, 800);
        win.on_configure(2, 1920, 1080);
        assert_eq!(win.bufferless_ack(), None, "the surface is still 1280x800");
        let plan = win.plan_commit();
        assert_eq!(
            plan,
            CommitPlan {
                ack: Some(2),
                viewport_dst: logical(1920, 1080)
            }
        );
    }

    #[test]
    fn latest_of_several_serials_acked() {
        let mut win = mapped(100, 100);
        win.on_configure(5, 150, 150);
        win.on_configure(6, 160, 160);
        win.on_configure(7, 150, 150);
        assert_eq!(commit(&mut win), Some(7));
        assert_eq!(win.bufferless_ack(), None);
        assert_eq!(win.plan_commit().ack, None);
    }

    #[test]
    fn first_buffer_commit_always_acks_initial_configure() {
        let mut win = window(1280, 800);
        assert_eq!(win.plan_commit().ack, None, "no configure yet");
        win.on_configure(3, 0, 0);
        win.on_configure(4, 1920, 1080);
        assert_eq!(win.bufferless_ack(), None, "no buffer yet");
        assert_eq!(commit(&mut win), Some(4));
        assert_eq!(win.plan_commit().ack, None);
    }

    #[test]
    fn state_only_configure_acked_without_buffer() {
        let mut win = mapped(1280, 800);
        win.on_configure(2, 1280, 800);
        assert_eq!(win.bufferless_ack(), Some(2));
        win.bufferless_committed(Some(2));
        assert_eq!(win.bufferless_ack(), None);
        assert_eq!(win.plan_commit().ack, None);
    }

    #[test]
    fn plan_commit_is_pure_until_committed() {
        let mut win = mapped(1280, 800);
        win.on_configure(2, 1280, 800);
        win.on_configure(3, 1280, 800);
        let first = win.plan_commit();
        assert_eq!(win.plan_commit(), first);
        assert_eq!(win.bufferless_ack(), Some(3));
        assert_eq!(win.bufferless_ack(), Some(3));
        assert_eq!(first.ack, Some(3));
        win.committed(&first);
        assert_eq!(win.plan_commit().ack, None);
        assert_eq!(win.bufferless_ack(), None);
    }

    #[test]
    fn preferred_scale_before_and_after_first_configure() {
        let mut win = window(1280, 720);
        let g = win.on_preferred_scale(scale(180)).unwrap();
        assert_eq!(g.buffer_px, Size::new(1920, 1080).unwrap());
        assert_eq!(win.on_preferred_scale(scale(180)), None, "unchanged");

        win.on_configure(1, 1000, 500);
        assert_eq!(win.current().buffer_px, Size::new(1500, 750).unwrap());
        let g = win.on_preferred_scale(scale(240)).unwrap();
        assert_eq!(g.host_logical, logical(1000, 500));
        assert_eq!(g.buffer_px, Size::new(2000, 1000).unwrap());
        assert_eq!(commit(&mut win), Some(1));
    }

    #[test]
    fn scale_change_between_configure_and_commit_still_acks() {
        let mut win = mapped(1280, 800);
        win.on_configure(2, 1000, 800);
        win.on_preferred_scale(scale(180));
        let plan = win.plan_commit();
        assert_eq!(plan.ack, Some(2));
        assert_eq!(plan.viewport_dst, logical(1000, 800));
        assert_eq!(win.current().buffer_px, Size::new(1500, 1200).unwrap());

        win.committed(&plan);
        win.on_configure(3, 1000, 800);
        win.on_preferred_scale(scale(120));
        assert_eq!(
            win.bufferless_ack(),
            Some(3),
            "state-only despite the new scale"
        );
    }

    #[test]
    fn older_unmatched_serial_dropped_after_newer_ack() {
        let mut win = mapped(100, 100);
        win.on_configure(10, 200, 200); // S1: to B
        win.on_configure(11, 300, 300); // S2: to C, acked with a C buffer
        assert_eq!(commit(&mut win), Some(11));
        win.on_configure(12, 200, 200); // S3: back to B, acked with a B buffer
        assert_eq!(commit(&mut win), Some(12));
        // A skipped frame must not ack S1, which S2's ack discarded on the host.
        assert_eq!(win.bufferless_ack(), None);
    }

    #[test]
    fn bufferless_ack_never_older_than_last_acked() {
        let mut win = mapped(100, 100);
        win.on_configure(5, 100, 100); // state-only
        win.on_configure(6, 200, 200);
        assert_eq!(win.bufferless_ack(), Some(5));
        assert_eq!(commit(&mut win), Some(6));
        assert_eq!(win.bufferless_ack(), None, "5 arrived before the acked 6");
        win.on_configure(7, 100, 100);
        win.on_configure(8, 200, 200); // state-only for the 200x200 surface
        assert_eq!(win.bufferless_ack(), Some(8));
        win.bufferless_committed(Some(8));
        assert_eq!(win.bufferless_ack(), None);
        assert_eq!(win.plan_commit().ack, None, "7 arrived before the acked 8");
    }

    #[test]
    fn serials_are_ordered_by_arrival_not_value() {
        let mut win = window(100, 100);
        win.on_configure(u32::MAX, 0, 0);
        assert_eq!(commit(&mut win), Some(u32::MAX));
        win.on_configure(0, 100, 100);
        win.on_configure(1, 100, 100);
        assert_eq!(win.bufferless_ack(), Some(1));
        win.bufferless_committed(Some(1));
        assert_eq!(win.bufferless_ack(), None);
    }

    #[test]
    fn unscalable_configure_keeps_the_previous_size() {
        let mut win = mapped(1280, 800);
        win.on_preferred_scale(scale(240));
        assert_eq!(win.on_configure(2, i32::MAX, 800), None);
        assert_eq!(win.current().host_logical, logical(1280, 800));
        assert_eq!(
            win.bufferless_ack(),
            Some(2),
            "answered like a state-only configure"
        );
    }

    #[test]
    fn enter_leave_toggles_visibility() {
        let mut win = window(100, 100);
        assert!(!win.visible());
        win.on_enter(HostOutputKey(1));
        win.on_enter(HostOutputKey(2));
        assert!(win.visible());
        win.on_leave(HostOutputKey(1));
        assert!(win.visible());
        win.on_leave(HostOutputKey(2));
        assert!(!win.visible());
        win.on_leave(HostOutputKey(3));
        assert!(!win.visible());
    }
}
