// SPDX-License-Identifier: GPL-3.0-or-later
//! The xdg configure/ack order of the host window (m1a-plan "configure と ack"), checked on
//! the host protocol: the port of the S2 spike's `check_acks.py`
//! (`docs/research/evidence/nested-spike/`).
//!
//! - A buffer commit's ack names a pending serial whose target is the commit's viewport
//!   destination, and no newer pending serial has that target (only the newest match is
//!   acked); the first buffer commit acks the newest serial.
//! - A buffer commit without an ack leaves no pending serial of its destination behind.
//! - A bufferless ack names the newest pending serial whose target is the surface's size
//!   (the destination of the last buffer commit).
//! - Acking a serial drops it and every older one (wlroots discards them).
//! - At exit, no serial is pending ([`AckReport::exit_failures`]).
//!
//! An ack while a newer configure of another target is pending passes these rules (the
//! protocol allows it), but is stale: kokeWM applies every host event it has read before
//! it draws, so of configures that piled up it acks only the newest.
//! [`AckReport::stale_acks`] lists such acks for the tests that pile configures up.
//!
//! A configure's target is its size, a zero edge keeping the previous target's edge (the
//! initial window size before the first configure), as kokeWM's reducer derives it.

use crate::wire_log::WindowEvent;

/// What the check found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AckReport {
    pub(crate) configures: usize,
    pub(crate) buffer_acks: usize,
    pub(crate) bufferless_acks: usize,
    /// Acks sent while two or more configures were pending: (serial, pending count).
    pub(crate) stacked: Vec<(u32, usize)>,
    /// Acked serials that were not the newest pending one: a newer configure had been read
    /// before the ack.
    pub(crate) stale_acks: Vec<u32>,
    /// Serials still pending after the last event.
    pub(crate) pending: Vec<u32>,
    /// The serial of the last configure.
    pub(crate) last_serial: Option<u32>,
    /// The surface's logical size after the last buffer commit.
    pub(crate) surface: Option<(i32, i32)>,
    /// The target of the last configure.
    pub(crate) last_target: Option<(i32, i32)>,
    pub(crate) failures: Vec<String>,
}

impl AckReport {
    /// True once every configure is answered and the surface has the last one's size.
    pub(crate) fn settled(&self) -> bool {
        self.pending.is_empty() && self.last_target.is_some() && self.surface == self.last_target
    }

    /// The failures of a session that has ended: those of the replay, and serials that were
    /// never answered.
    pub(crate) fn exit_failures(&self) -> Vec<String> {
        let mut failures = self.failures.clone();
        if !self.pending.is_empty() {
            failures.push(format!("serials still pending at exit: {:?}", self.pending));
        }
        failures
    }
}

/// Replays `events` of a window whose initial size is `initial`.
pub(crate) fn check(events: &[WindowEvent], initial: (i32, i32)) -> AckReport {
    let mut r = AckReport::default();
    let mut pending: Vec<(u32, (i32, i32))> = Vec::new();
    let mut target = initial;
    for (n, event) in events.iter().enumerate() {
        match *event {
            WindowEvent::Configure { serial, size } => {
                r.configures += 1;
                r.last_serial = Some(serial);
                let edge = |configured: i32, previous: i32| {
                    if configured > 0 { configured } else { previous }
                };
                target = (edge(size.0, target.0), edge(size.1, target.1));
                r.last_target = Some(target);
                pending.push((serial, target));
            }
            WindowEvent::Commit {
                ack,
                buffer: true,
                dst,
                ..
            } => {
                let Some(dst) = dst else {
                    r.failures
                        .push(format!("event {n}: a buffer commit without a viewport"));
                    continue;
                };
                match ack {
                    Some(serial) => {
                        r.buffer_acks += 1;
                        if r.surface.is_none()
                            && pending.last().is_some_and(|&(newest, _)| newest != serial)
                        {
                            r.failures.push(format!(
                                "event {n}: the first buffer acks {serial}, not the newest \
                                 {pending:?}"
                            ));
                        }
                        take(&mut r, &mut pending, n, serial, dst, "buffer");
                    }
                    None => {
                        let missed: Vec<u32> = pending
                            .iter()
                            .filter(|&&(_, t)| t == dst || r.surface.is_none())
                            .map(|&(s, _)| s)
                            .collect();
                        if !missed.is_empty() {
                            r.failures.push(format!(
                                "event {n}: missed ack: a {}x{} buffer without an ack while \
                                 {missed:?} are pending",
                                dst.0, dst.1
                            ));
                        }
                    }
                }
                r.surface = Some(dst);
            }
            WindowEvent::Commit {
                ack: Some(serial),
                buffer: false,
                ..
            } => {
                r.bufferless_acks += 1;
                match r.surface {
                    Some(surface) => {
                        take(&mut r, &mut pending, n, serial, surface, "bufferless");
                    }
                    None => r.failures.push(format!(
                        "event {n}: a bufferless ack before the first buffer"
                    )),
                }
            }
            WindowEvent::Commit { .. } | WindowEvent::FrameDone => {}
        }
    }
    r.pending = pending.iter().map(|&(s, _)| s).collect();
    r
}

/// Settles the ack of `serial` by a commit of logical `size`.
fn take(
    r: &mut AckReport,
    pending: &mut Vec<(u32, (i32, i32))>,
    n: usize,
    serial: u32,
    size: (i32, i32),
    what: &str,
) {
    let Some(i) = pending.iter().position(|&(s, _)| s == serial) else {
        let serials: Vec<u32> = pending.iter().map(|&(s, _)| s).collect();
        r.failures.push(format!(
            "event {n}: {what} ack of serial {serial} that is not pending {serials:?}"
        ));
        return;
    };
    let target = pending[i].1;
    if target != size {
        r.failures.push(format!(
            "event {n}: {what} ack of serial {serial} (target {}x{}) on size {}x{}",
            target.0, target.1, size.0, size.1
        ));
    }
    let newer: Vec<u32> = pending[i + 1..]
        .iter()
        .filter(|&&(_, t)| t == size)
        .map(|&(s, _)| s)
        .collect();
    if !newer.is_empty() {
        r.failures.push(format!(
            "event {n}: {what} ack of serial {serial} although newer matching serials \
             {newer:?} are pending"
        ));
    }
    if pending.len() >= 2 {
        r.stacked.push((serial, pending.len()));
    }
    if i + 1 < pending.len() {
        r.stale_acks.push(serial);
    }
    pending.drain(..=i);
}

#[cfg(test)]
mod tests {
    use super::{AckReport, check};
    use crate::wire_log::WindowEvent;

    const INITIAL: (i32, i32) = (1280, 800);

    fn configure(serial: u32, w: i32, h: i32) -> WindowEvent {
        WindowEvent::Configure {
            serial,
            size: (w, h),
        }
    }

    fn buffer(w: i32, h: i32, ack: Option<u32>) -> WindowEvent {
        WindowEvent::Commit {
            ack,
            buffer: true,
            size: Some((w, h)),
            dst: Some((w, h)),
            damage: vec![],
        }
    }

    fn bufferless(ack: Option<u32>) -> WindowEvent {
        WindowEvent::Commit {
            ack,
            buffer: false,
            size: None,
            dst: None,
            damage: vec![],
        }
    }

    fn run(events: &[WindowEvent]) -> AckReport {
        check(events, INITIAL)
    }

    #[test]
    fn a_clean_session_passes() {
        let r = run(&[
            bufferless(None),
            configure(3, 0, 0),
            buffer(1280, 800, Some(3)),
            WindowEvent::FrameDone,
            configure(4, 1920, 1080),
            buffer(1920, 1080, Some(4)),
            buffer(1920, 1080, None),
            configure(5, 1920, 1080),
            bufferless(Some(5)),
        ]);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert_eq!((r.configures, r.buffer_acks, r.bufferless_acks), (3, 2, 1));
        assert!(r.settled());
    }

    #[test]
    fn stacked_configures_ack_only_the_newest_match() {
        let r = run(&[
            configure(1, 0, 0),
            buffer(1280, 800, Some(1)),
            configure(2, 1066, 600),
            configure(3, 853, 682),
            configure(4, 1920, 1080),
            buffer(1920, 1080, Some(4)),
        ]);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert_eq!(r.stacked, [(4, 3)]);
        assert!(r.settled());

        let older = run(&[
            configure(1, 0, 0),
            buffer(1280, 800, Some(1)),
            configure(2, 1920, 1080),
            configure(3, 1920, 1080),
            buffer(1920, 1080, Some(2)),
        ]);
        assert_eq!(older.failures.len(), 1, "{:?}", older.failures);
        assert!(older.failures[0].contains("newer matching"));
    }

    /// Configures of different sizes that piled up, acked one by one (a render between two
    /// of them): each ack names a pending serial of its size, so the rules pass it, but all
    /// but the last were stale.
    #[test]
    fn acking_stacked_configures_one_by_one_is_stale() {
        let one_by_one = run(&[
            configure(1, 0, 0),
            buffer(1280, 800, Some(1)),
            configure(6, 1920, 1080),
            configure(7, 800, 600),
            configure(8, 1366, 768),
            buffer(1920, 1080, Some(6)),
            buffer(800, 600, Some(7)),
            buffer(1366, 768, Some(8)),
        ]);
        assert!(one_by_one.failures.is_empty(), "{:?}", one_by_one.failures);
        assert_eq!(one_by_one.stale_acks, [6, 7]);

        let newest_only = run(&[
            configure(1, 0, 0),
            buffer(1280, 800, Some(1)),
            configure(6, 1920, 1080),
            configure(7, 800, 600),
            configure(8, 1366, 768),
            buffer(1366, 768, Some(8)),
        ]);
        assert!(newest_only.stale_acks.is_empty(), "{newest_only:?}");

        let state_only_then_resize = run(&[
            configure(1, 0, 0),
            buffer(1280, 800, Some(1)),
            configure(2, 1280, 800),
            configure(3, 800, 600),
            bufferless(Some(2)),
            buffer(800, 600, Some(3)),
        ]);
        assert_eq!(state_only_then_resize.stale_acks, [2]);
    }

    #[test]
    fn wrong_sizes_unknown_serials_and_missed_acks_fail() {
        let wrong_size = run(&[
            configure(1, 0, 0),
            buffer(1280, 800, Some(1)),
            configure(2, 800, 600),
            buffer(1280, 800, Some(2)),
        ]);
        assert!(wrong_size.failures[0].contains("on size 1280x800"));

        let unknown = run(&[configure(1, 0, 0), buffer(1280, 800, Some(9))]);
        assert!(
            unknown.failures.iter().any(|f| f.contains("not pending")),
            "{:?}",
            unknown.failures
        );

        let missed = run(&[
            configure(1, 0, 0),
            buffer(1280, 800, Some(1)),
            configure(2, 800, 600),
            buffer(800, 600, None),
        ]);
        assert!(missed.failures[0].contains("missed ack"));
        assert!(!missed.settled());

        let acked_twice = run(&[
            configure(1, 0, 0),
            buffer(1280, 800, Some(1)),
            bufferless(Some(1)),
        ]);
        assert!(acked_twice.failures[0].contains("not pending"));
    }

    #[test]
    fn the_first_buffer_acks_the_newest_serial() {
        let r = run(&[
            configure(1, 0, 0),
            configure(2, 0, 0),
            buffer(1280, 800, Some(1)),
        ]);
        assert!(
            r.failures.iter().any(|f| f.contains("not the newest")),
            "{:?}",
            r.failures
        );
        let bufferless_first = run(&[configure(1, 0, 0), bufferless(Some(1))]);
        assert!(bufferless_first.failures[0].contains("before the first buffer"));
    }

    #[test]
    fn a_zero_edge_keeps_the_previous_target() {
        let r = run(&[
            configure(1, 0, 0),
            buffer(1280, 800, Some(1)),
            configure(2, 640, 0),
            buffer(640, 800, Some(2)),
        ]);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert_eq!(r.last_target, Some((640, 800)));
    }

    #[test]
    fn a_configure_still_pending_at_exit_fails_the_exit_check() {
        let pending = run(&[
            configure(1, 0, 0),
            buffer(1280, 800, Some(1)),
            configure(2, 1920, 1080),
        ]);
        assert!(pending.failures.is_empty(), "{:?}", pending.failures);
        assert_eq!(
            pending.exit_failures(),
            ["serials still pending at exit: [2]"]
        );
        assert_eq!(pending.last_serial, Some(2));

        let clean = run(&[configure(1, 0, 0), buffer(1280, 800, Some(1))]);
        assert!(clean.exit_failures().is_empty());

        let missed = run(&[configure(1, 0, 0), buffer(1280, 800, None)]);
        assert_eq!(
            missed.exit_failures().len(),
            2,
            "{:?}",
            missed.exit_failures()
        );
    }

    #[test]
    fn a_pending_state_only_configure_is_not_settled() {
        let r = run(&[
            configure(1, 0, 0),
            buffer(1280, 800, Some(1)),
            configure(2, 1280, 800),
        ]);
        assert!(r.failures.is_empty());
        assert_eq!(r.pending, [2]);
        assert!(!r.settled());
    }
}
