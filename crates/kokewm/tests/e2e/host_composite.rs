// SPDX-License-Identifier: GPL-3.0-or-later
//! What a failed screen oracle means (m1a-plan, "段階 3 の gles2 の黒い画面"). The one
//! tolerated case is a host that composited kokeWM's finished frame wrongly once: a
//! recomposite that kokewm cannot see shows the expected picture, kokewm committed nothing
//! meanwhile, and the frame's buffer went to the host with its write fence pending. Every
//! other case is a failure. The exact comparisons tolerate it (`nested_pattern`, and
//! `nested_debug` once per test); the other oracles report the diagnosis with their failure.

use std::fmt;

use crate::commit_trace::CommitTrace;

/// What a recomposite that kokewm cannot see showed.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Recomposite {
    /// The screen then showed the expected picture (what the failed oracle waits for).
    pub(crate) expected: bool,
    /// The buffers kokewm committed from the failed oracle's last capture to the
    /// recomposite's last capture.
    pub(crate) commits: usize,
}

/// The meaning of a failed screen oracle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Diagnosis {
    /// The host composited kokeWM's last frame wrongly once: the recomposite shows it
    /// exactly, and its buffer went to the host with its write fence pending. Tolerated.
    HostCompositeAnomaly(CommitTrace),
    /// Even the recomposite does not show the picture.
    NotShownAfterRecomposite,
    /// kokewm committed during the recomposite, which may show that newer frame.
    Inconclusive { commits: usize },
    /// kokewm.log has no presenter line for the last buffer commit.
    Untraced,
    /// The last frame's buffer went to the host without a pending write fence in its
    /// reservation (the GPU was done, the fence was not attached, or kokewm could not ask),
    /// so nothing shows that the host waited for kokeWM's rendering.
    NoPendingWriteFence(CommitTrace),
}

impl Diagnosis {
    /// The diagnosis from what the `recomposite` showed and the presenter line of the last
    /// buffer commit before it, if there is one.
    pub(crate) fn of(recomposite: Recomposite, last_commit: Option<CommitTrace>) -> Self {
        if !recomposite.expected {
            return Self::NotShownAfterRecomposite;
        }
        if recomposite.commits > 0 {
            return Self::Inconclusive {
                commits: recomposite.commits,
            };
        }
        match last_commit {
            None => Self::Untraced,
            Some(trace) if trace.write_fence_pending == Some(true) => {
                Self::HostCompositeAnomaly(trace)
            }
            Some(trace) => Self::NoPendingWriteFence(trace),
        }
    }

    /// True for the one tolerated case, [`Diagnosis::HostCompositeAnomaly`].
    pub(crate) fn is_tolerated(&self) -> bool {
        matches!(self, Self::HostCompositeAnomaly(_))
    }
}

impl fmt::Display for Diagnosis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HostCompositeAnomaly(trace) => write!(
                f,
                "a host composite anomaly: a recomposite kokewm cannot see shows the expected \
                 picture with no kokewm commit meanwhile, and the last frame's buffer went \
                 to the host with its write fence pending ({})",
                fields(trace)
            ),
            Self::NotShownAfterRecomposite => write!(
                f,
                "a recomposite kokewm cannot see does not show the expected picture either"
            ),
            Self::Inconclusive { commits } => write!(
                f,
                "inconclusive: a recomposite kokewm cannot see shows the expected picture, but \
                 kokewm committed {commits} buffers meanwhile"
            ),
            Self::Untraced => write!(
                f,
                "a recomposite kokewm cannot see shows the expected picture, but kokewm.log has \
                 no presenter line for the last buffer commit"
            ),
            Self::NoPendingWriteFence(trace) => write!(
                f,
                "a recomposite kokewm cannot see shows the expected picture, but the last \
                 frame's buffer went to the host without a pending write fence ({})",
                fields(trace)
            ),
        }
    }
}

/// `trace` as the presenter logs it.
fn fields(trace: &CommitTrace) -> String {
    let pending = trace
        .write_fence_pending
        .map_or_else(|| "unknown".to_owned(), |p| p.to_string());
    format!(
        "host_buffer={} gpu_point={} write_fence_pending={pending} point_reached={}",
        trace.host_buffer, trace.gpu_point, trace.point_reached
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn traced(write_fence_pending: Option<bool>, point_reached: bool) -> CommitTrace {
        CommitTrace {
            host_buffer: 1,
            gpu_point: 4,
            write_fence_pending,
            point_reached,
        }
    }

    const EXACT: Recomposite = Recomposite {
        expected: true,
        commits: 0,
    };

    #[test]
    fn only_an_exact_recomposite_of_a_fenced_frame_is_tolerated() {
        let fenced = traced(Some(true), false);
        let diagnosis = Diagnosis::of(EXACT, Some(fenced));
        assert_eq!(diagnosis, Diagnosis::HostCompositeAnomaly(fenced));
        assert!(diagnosis.is_tolerated());
    }

    #[test]
    fn every_other_case_fails() {
        let fenced = Some(traced(Some(true), false));
        for (recomposite, last, expected) in [
            (
                Recomposite {
                    expected: false,
                    commits: 0,
                },
                fenced,
                Diagnosis::NotShownAfterRecomposite,
            ),
            (
                Recomposite {
                    expected: true,
                    commits: 2,
                },
                fenced,
                Diagnosis::Inconclusive { commits: 2 },
            ),
            (EXACT, None, Diagnosis::Untraced),
            (
                EXACT,
                Some(traced(Some(false), true)),
                Diagnosis::NoPendingWriteFence(traced(Some(false), true)),
            ),
            (
                EXACT,
                Some(traced(Some(false), false)),
                Diagnosis::NoPendingWriteFence(traced(Some(false), false)),
            ),
            (
                EXACT,
                Some(traced(None, false)),
                Diagnosis::NoPendingWriteFence(traced(None, false)),
            ),
        ] {
            let diagnosis = Diagnosis::of(recomposite, last);
            assert_eq!(diagnosis, expected, "{recomposite:?} {last:?}");
            assert!(!diagnosis.is_tolerated(), "{diagnosis}");
        }
    }

    #[test]
    fn a_recomposite_without_the_picture_outranks_the_rest() {
        let blank = Recomposite {
            expected: false,
            commits: 3,
        };
        assert_eq!(
            Diagnosis::of(blank, None),
            Diagnosis::NotShownAfterRecomposite
        );
    }

    #[test]
    fn the_diagnosis_reads_as_a_sentence_with_its_numbers() {
        let text = Diagnosis::Inconclusive { commits: 2 }.to_string();
        assert!(text.contains("committed 2 buffers"), "{text}");
        let text = Diagnosis::NoPendingWriteFence(traced(Some(false), false)).to_string();
        assert!(
            text.contains("gpu_point=4") && text.contains("write_fence_pending=false"),
            "{text}"
        );
    }
}
