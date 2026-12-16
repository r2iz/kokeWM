// SPDX-License-Identifier: GPL-3.0-or-later
//! How long the heads of a TTY run took to show a frame again (m2-plan 7.3, 7.5: the resume's
//! latency): after each resume, from the seat's activation to the slowest head's first flip
//! (the activation from the log, each head's modeset from its render to its flip from the
//! stats), and the spread of such times.

use std::fmt;

use super::session::Resume;

/// A resume and how long the heads took to show a frame after it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ResumeLatency {
    /// The resume's number, from 1.
    pub(crate) n: usize,
    /// The activation's time (the seat's enable callback to kokewm's line), in ms.
    pub(crate) activation_ms: Option<f64>,
    /// Each head's modeset after the resume, from its render to its flip, in ms.
    pub(crate) first_flips_ms: Vec<(String, f64)>,
}

impl ResumeLatency {
    /// The activation and the slowest head's first flip together, in ms: `None` without the
    /// activation's time or a head's first flip.
    pub(crate) fn total_ms(&self) -> Option<f64> {
        let slowest = self
            .first_flips_ms
            .iter()
            .map(|&(_, ms)| ms)
            .reduce(f64::max)?;
        Some(self.activation_ms? + slowest)
    }
}

impl fmt::Display for ResumeLatency {
    /// `resume 2: 151.0 ms (activation 120.0 ms; first flips HDMI-A-2 30.1 ms, DP-2 31.0 ms)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "resume {}: ", self.n)?;
        match (self.total_ms(), self.activation_ms) {
            (Some(total), Some(activation)) => {
                write!(f, "{total:.1} ms (activation {activation:.1} ms; ")?;
            }
            (None, Some(activation)) => write!(f, "(activation {activation:.1} ms; ")?,
            (_, None) => f.write_str("(activation not logged; ")?,
        }
        let flips: Vec<String> = self
            .first_flips_ms
            .iter()
            .map(|(head, ms)| format!("{head} {ms:.1} ms"))
            .collect();
        if flips.is_empty() {
            f.write_str("no first flip)")
        } else {
            write!(f, "first flips {})", flips.join(", "))
        }
    }
}

/// The latency of each of `resumes`, the heads' modesets after their first being the resumes'
/// in order: each head's `(name, modeset flips)` (the seq and the nanoseconds from render to
/// flip of each modeset that flipped, the start's first).
pub(crate) fn resume_latencies(
    resumes: &[Resume],
    heads: &[(&str, &[(u64, u64)])],
) -> Vec<ResumeLatency> {
    const NS_PER_MS: f64 = 1e6;
    resumes
        .iter()
        .enumerate()
        .map(|(i, resume)| ResumeLatency {
            n: i + 1,
            activation_ms: resume.activation_us.map(|us| us as f64 / 1000.0),
            first_flips_ms: heads
                .iter()
                .filter_map(|&(head, flips)| {
                    let &(_, ns) = flips.get(i + 1)?;
                    Some((head.to_owned(), ns as f64 / NS_PER_MS))
                })
                .collect(),
        })
        .collect()
}

/// The spread of a set of times in ms, by nearest rank as the GPU tests' `ResumeCycles`
/// reports theirs (the q-th percentile at round(q / 100 * (count - 1)) in order).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Spread {
    pub(crate) count: usize,
    pub(crate) min: f64,
    pub(crate) p50: f64,
    pub(crate) max: f64,
}

/// The spread of `values` (ms), `None` for none.
pub(crate) fn spread(values: &[f64]) -> Option<Spread> {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let last = sorted.len().checked_sub(1)?;
    Some(Spread {
        count: sorted.len(),
        min: sorted[0],
        p50: sorted[(50 * last + 50) / 100],
        max: sorted[last],
    })
}

impl fmt::Display for Spread {
    /// `3: min 10.0 ms, p50 20.0 ms, max 30.0 ms`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: min {:.1} ms, p50 {:.1} ms, max {:.1} ms",
            self.count, self.min, self.p50, self.max
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{ResumeLatency, Spread, resume_latencies, spread};
    use crate::tty_report::session::Resume;

    const MS: u64 = 1_000_000;

    #[test]
    fn each_resume_waits_for_its_activation_and_the_slowest_heads_first_flip() {
        let resumes = [
            Resume {
                flip_pending: false,
                activation_us: Some(120_000),
            },
            Resume {
                flip_pending: true,
                activation_us: None,
            },
        ];
        let hdmi: &[(u64, u64)] = &[(1, 40 * MS), (11, 30 * MS), (21, 32 * MS)];
        let dp2: &[(u64, u64)] = &[(1, 50 * MS), (12, 31 * MS)];
        let latencies = resume_latencies(&resumes, &[("HDMI-A-2", hdmi), ("DP-2", dp2)]);
        assert_eq!(
            latencies,
            [
                ResumeLatency {
                    n: 1,
                    activation_ms: Some(120.0),
                    first_flips_ms: vec![("HDMI-A-2".to_owned(), 30.0), ("DP-2".to_owned(), 31.0)],
                },
                ResumeLatency {
                    n: 2,
                    activation_ms: None,
                    first_flips_ms: vec![("HDMI-A-2".to_owned(), 32.0)],
                },
            ]
        );
        assert_eq!(latencies[0].total_ms(), Some(151.0));
        assert_eq!(latencies[1].total_ms(), None, "no activation's time");
        assert_eq!(
            latencies[0].to_string(),
            "resume 1: 151.0 ms (activation 120.0 ms; first flips HDMI-A-2 30.0 ms, DP-2 31.0 ms)"
        );
        assert_eq!(
            latencies[1].to_string(),
            "resume 2: (activation not logged; first flips HDMI-A-2 32.0 ms)"
        );
    }

    #[test]
    fn the_spread_is_by_nearest_rank() {
        assert_eq!(spread(&[]), None);
        assert_eq!(
            spread(&[30.0, 10.0, 20.0, 40.0]),
            Some(Spread {
                count: 4,
                min: 10.0,
                p50: 30.0,
                max: 40.0
            })
        );
        assert_eq!(
            spread(&[5.0]).unwrap().to_string(),
            "1: min 5.0 ms, p50 5.0 ms, max 5.0 ms"
        );
    }
}
