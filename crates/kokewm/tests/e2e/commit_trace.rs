// SPDX-License-Identifier: GPL-3.0-or-later
//! The line kokewm's presenter logs for each frame just before its buffer goes to the host
//! (with [`TARGET`] at trace level in `KOKEWM_LOG`), and the buffer commit on the host
//! connection that each line belongs to: the state of a frame's fences when the host got
//! its buffer.

use crate::wire_log;

/// The presenter's target.
pub(crate) const TARGET: &str = "kokewm_core::output::nested::presenter";
/// The message of its line (`COMMIT_TRACE` of kokewm-core's presenter).
const MESSAGE: &str = "committing a frame to the host";

/// The fences of one frame when its buffer went to the host.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommitTrace {
    /// kokewm's id of the host buffer (not the `wl_buffer` id).
    pub(crate) host_buffer: u32,
    /// The frame's point on kokewm's GPU timeline.
    pub(crate) gpu_point: u64,
    /// Whether the buffer's reservation held a write fence that had not signalled; `None`
    /// if kokewm could not ask.
    pub(crate) write_fence_pending: Option<bool>,
    /// Whether the GPU had reached the frame's point, asked after the reservation.
    pub(crate) point_reached: bool,
}

impl CommitTrace {
    /// True if the buffer went to the host while the GPU was still drawing into it, and its
    /// reservation held no write fence for the host to wait for: the implicit sync contract
    /// (ADR-015) was broken. The fence was asked for first, so a fence found signalled whose
    /// point was not reached later was never attached.
    pub(crate) fn breaks_implicit_sync(&self) -> bool {
        self.write_fence_pending == Some(false) && !self.point_reached
    }

    /// True if the buffer went to the host before the GPU finished it, with that rendering's
    /// write fence pending in its reservation: a host that shows the frame right waited for
    /// the fence.
    pub(crate) fn left_the_host_waiting(&self) -> bool {
        self.write_fence_pending == Some(true) && !self.point_reached
    }
}

/// The buffer commits of kokewm's host connection in `log` (its standard error, see
/// `wire_log`), in order, each with the presenter line logged for it since the previous
/// commit: `None` if there is none (the trace was off, or the line is missing).
pub(crate) fn buffer_commits(log: &str) -> Vec<Option<CommitTrace>> {
    let mut commits = Vec::new();
    let mut traced = None;
    let mut attached = false;
    for line in log.lines() {
        if let Some(trace) = parse_line(line) {
            traced = Some(trace);
            continue;
        }
        let Some(m) = wire_log::message(line) else {
            continue;
        };
        match (m.sent, m.interface.as_str(), m.name.as_str()) {
            (true, "wl_surface", "attach") => {
                attached = m.args.first().is_some_and(|buffer| buffer != "null");
            }
            (true, "wl_surface", "commit") => {
                let trace = traced.take();
                if std::mem::take(&mut attached) {
                    commits.push(trace);
                }
            }
            _ => {}
        }
    }
    commits
}

/// What in `log` breaks kokewm's side of the implicit sync contract (ADR-015): no buffer
/// commit at all, buffer commits without their presenter line, and buffers that went to
/// the host while the GPU was still drawing into them without a write fence in their
/// reservation, or with a reservation kokewm could not ask about. Empty if nothing does.
pub(crate) fn implicit_sync_failures(log: &str) -> Vec<String> {
    let commits = buffer_commits(log);
    if commits.is_empty() {
        return vec!["kokewm committed no buffer to the host".to_owned()];
    }
    let mut failures = Vec::new();
    let untraced = commits.iter().filter(|c| c.is_none()).count();
    if untraced > 0 {
        failures.push(format!(
            "{untraced} of {} buffer commits have no presenter line",
            commits.len()
        ));
    }
    let unfenced: Vec<_> = commits
        .iter()
        .flatten()
        .filter(|c| c.breaks_implicit_sync() || c.write_fence_pending.is_none())
        .collect();
    if !unfenced.is_empty() {
        failures.push(format!(
            "frames went to the host unfinished without a write fence, or unasked: \
             {unfenced:?}"
        ));
    }
    failures
}

/// The presenter line in `line`, if it is one: the message after the target, then
/// `key=value` fields.
fn parse_line(line: &str) -> Option<CommitTrace> {
    let (_, rest) = line.split_once(TARGET)?;
    let fields = rest.strip_prefix(": ")?.strip_prefix(MESSAGE)?;
    let field = |name: &str| {
        fields
            .split_whitespace()
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
    };
    Some(CommitTrace {
        host_buffer: field("host_buffer")?.parse().ok()?,
        gpu_point: field("gpu_point")?.parse().ok()?,
        write_fence_pending: match field("write_fence_pending")? {
            "unknown" => None,
            value => Some(value.parse().ok()?),
        },
        point_reached: field("point_reached")?.parse().ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "\
2026-09-30T12:00:00.000001Z  INFO kokewm_core::app::nested: listening socket=\"kokewm-0\"
2026-09-30T12:00:00.100000Z TRACE kokewm_core::output::nested::presenter: committing a frame to the host host_buffer=0 gpu_point=2 write_fence_pending=true point_reached=false
[100.100][rs] -> wl_surface@10.attach(wl_buffer@12, 0, 0)
[100.101][rs] -> wl_surface@10.damage_buffer(0, 0, 1280, 800)
[100.102][rs] -> wl_surface@10.frame(wl_callback@13)
[100.103][rs] -> wl_surface@10.commit()
[100.200][rs] <- wl_callback@13.done, (1)
[100.300][rs] -> wl_surface@10.frame(wl_callback@14)
[100.301][rs] -> xdg_surface@21.ack_configure(4)
[100.302][rs] -> wl_surface@10.commit()
2026-09-30T12:00:00.400000Z TRACE kokewm_core::output::nested::presenter: committing a frame to the host host_buffer=1 gpu_point=3 write_fence_pending=unknown query_error=the fd is not a dma-buf point_reached=true
[100.400][rs] -> wl_surface@10.attach(wl_buffer@15, 0, 0)
[100.401][rs] -> wl_surface@10.commit()
2026-09-30T12:00:00.500000Z TRACE kokewm_core::output::nested::presenter: committing a frame to the host host_buffer=0 gpu_point=4 write_fence_pending=false point_reached=false
2026-09-30T12:00:00.500100Z  WARN kokewm_core::app::nested: the host commit failed
[100.600][rs] -> wl_surface@10.frame(wl_callback@16)
[100.601][rs] -> wl_surface@10.commit()
[100.700][rs] -> wl_surface@10.attach(wl_buffer@12, 0, 0)
[100.701][rs] -> wl_surface@10.commit()
";

    #[test]
    fn each_buffer_commit_gets_the_line_logged_just_before_it() {
        assert_eq!(
            buffer_commits(LOG),
            [
                Some(CommitTrace {
                    host_buffer: 0,
                    gpu_point: 2,
                    write_fence_pending: Some(true),
                    point_reached: false,
                }),
                Some(CommitTrace {
                    host_buffer: 1,
                    gpu_point: 3,
                    write_fence_pending: None,
                    point_reached: true,
                }),
                None,
            ],
            "the bufferless commit takes no line, and the line of a frame that never \
             reached the host is not a later commit's"
        );
    }

    #[test]
    fn a_log_without_trace_lines_has_untraced_commits() {
        let wire_only: String = LOG
            .lines()
            .filter(|l| !l.contains(TARGET))
            .map(|l| format!("{l}\n"))
            .collect();
        assert_eq!(buffer_commits(&wire_only), [None, None, None]);
    }

    #[test]
    fn only_an_unfinished_frame_without_a_write_fence_breaks_implicit_sync() {
        let trace = |write_fence_pending, point_reached| CommitTrace {
            host_buffer: 0,
            gpu_point: 1,
            write_fence_pending,
            point_reached,
        };
        assert!(trace(Some(false), false).breaks_implicit_sync());
        for (pending, reached) in [
            (Some(true), false),
            (Some(true), true),
            (Some(false), true),
            (None, false),
            (None, true),
        ] {
            assert!(
                !trace(pending, reached).breaks_implicit_sync(),
                "{pending:?} {reached}"
            );
        }
    }

    /// A buffer commit of `log` lines: the presenter line with these fields, then the
    /// attach and the commit.
    fn traced_commit(write_fence_pending: &str, point_reached: bool) -> String {
        format!(
            "2026-09-30T12:00:00.100000Z TRACE {TARGET}: {MESSAGE} host_buffer=0 gpu_point=2 \
             write_fence_pending={write_fence_pending} point_reached={point_reached}\n\
             [100.100][rs] -> wl_surface@10.attach(wl_buffer@12, 0, 0)\n\
             [100.103][rs] -> wl_surface@10.commit()\n"
        )
    }

    #[test]
    fn frames_finished_or_with_their_write_fence_pending_keep_implicit_sync() {
        let log = [
            traced_commit("true", false),
            traced_commit("true", true),
            traced_commit("false", true),
        ]
        .concat();
        assert_eq!(implicit_sync_failures(&log), Vec::<String>::new());
    }

    #[test]
    fn a_frame_sent_unfinished_without_a_write_fence_breaks_implicit_sync() {
        let log = [traced_commit("true", false), traced_commit("false", false)].concat();
        let failures = implicit_sync_failures(&log);
        assert!(
            failures.len() == 1
                && failures[0].contains("without a write fence")
                && failures[0].contains("write_fence_pending: Some(false)"),
            "{failures:?}"
        );
    }

    #[test]
    fn untraced_and_unasked_commits_break_implicit_sync() {
        let failures = implicit_sync_failures(LOG);
        assert!(
            failures.len() == 2
                && failures[0].contains("1 of 3 buffer commits have no presenter line")
                && failures[1].contains("unasked")
                && failures[1].contains("host_buffer: 1")
                && !failures[1].contains("host_buffer: 0"),
            "{failures:?}"
        );
    }

    #[test]
    fn a_log_without_buffer_commits_breaks_implicit_sync() {
        let bufferless = "[100.302][rs] -> wl_surface@10.commit()\n";
        for log in ["", bufferless] {
            let failures = implicit_sync_failures(log);
            assert!(
                failures.len() == 1 && failures[0].contains("no buffer"),
                "{log:?}: {failures:?}"
            );
        }
    }

    #[test]
    fn only_an_unfinished_frame_with_its_write_fence_pending_leaves_the_host_waiting() {
        let trace = |write_fence_pending, point_reached| CommitTrace {
            host_buffer: 0,
            gpu_point: 1,
            write_fence_pending,
            point_reached,
        };
        assert!(trace(Some(true), false).left_the_host_waiting());
        for (pending, reached) in [
            (Some(true), true),
            (Some(false), false),
            (Some(false), true),
            (None, false),
            (None, true),
        ] {
            assert!(
                !trace(pending, reached).left_the_host_waiting(),
                "{pending:?} {reached}"
            );
        }
    }
}
