// SPDX-License-Identifier: GPL-3.0-or-later
//! The stage-2 parity scenarios' parts (O4; tests only): a script of steps at the product's
//! frame cadence ([`Script`]), and the known differences a scenario allows ([`Known`]: what
//! the stage-4 contract cannot say, each with the largest delta recorded for it), checked
//! against a run's report ([`check`]).

use super::diff::{Report, Row};
use super::world::Step;

/// The product draws a frame each 16 ms while anything moves.
pub(crate) const FRAME_MS: u64 = 16;

/// Steps under construction, the clock moving on frame by frame.
pub(crate) struct Script {
    steps: Vec<Step>,
    t: u64,
}

impl Script {
    /// A script whose clock starts at 0.
    pub(crate) fn new() -> Self {
        Self {
            steps: vec![Step::At(0)],
            t: 0,
        }
    }

    /// A frame each [`FRAME_MS`] up to `ms` past the start (the last one at `ms`).
    pub(crate) fn until(&mut self, ms: u64) -> &mut Self {
        while self.t + FRAME_MS <= ms {
            self.t += FRAME_MS;
            self.steps.push(Step::At(self.t));
        }
        if self.t < ms {
            self.t = ms;
            self.steps.push(Step::At(ms));
        }
        self
    }

    /// The clock now, ms past the start.
    pub(crate) fn now(&self) -> u64 {
        self.t
    }

    pub(crate) fn then(&mut self, steps: impl IntoIterator<Item = Step>) -> &mut Self {
        self.steps.extend(steps);
        self
    }

    /// A key pressed and let go.
    pub(crate) fn press(&mut self, code: u32) -> &mut Self {
        self.then([Step::Key(code, true), Step::Key(code, false)])
    }

    /// A sample named `name`, the pointer's answers at `probes` too.
    pub(crate) fn sample(&mut self, name: &str, probes: &[(f64, f64)]) -> &mut Self {
        self.steps.push(Step::Sample {
            name: name.to_owned(),
            probes: probes.to_vec(),
        });
        self
    }

    pub(crate) fn done(&mut self) -> Vec<Step> {
        std::mem::take(&mut self.steps)
    }
}

/// A known difference: a class of rows the contract cannot say, and the largest |delta| its
/// numeric rows were measured at (none: rows without a number, or any size).
pub(crate) struct Known {
    pub(crate) class: &'static str,
    pub(crate) rows: fn(&Row) -> bool,
    pub(crate) bound: Option<f64>,
}

/// Each known class's rows and largest |delta| in `report`.
#[derive(Debug, Default)]
pub(crate) struct Tally {
    pub(crate) rows: usize,
    pub(crate) largest: f64,
}

/// Checks `report` (of scenario `name`) against `known`: it compared a sample, every number
/// in a row is finite, every row is of a known class, and each class's deltas are within its
/// bound. The classes' tallies, in `known`'s order.
pub(crate) fn check(name: &str, report: &Report, known: &[Known]) -> Vec<Tally> {
    assert!(report.samples > 0, "{name}: no sample compared");
    for row in &report.rows {
        assert!(
            row.delta.is_none_or(f64::is_finite),
            "{name}: a number that is not finite:\n{report}"
        );
    }
    let mut tallies: Vec<Tally> = known.iter().map(|_| Tally::default()).collect();
    let mut unknown = Vec::new();
    for row in &report.rows {
        match known.iter().position(|k| (k.rows)(row)) {
            Some(at) => {
                let tally = &mut tallies[at];
                tally.rows += 1;
                if let Some(d) = row.delta {
                    tally.largest = tally.largest.max(d.abs());
                }
            }
            None => unknown.push(row),
        }
    }
    println!("=== {name}: {} samples", report.samples);
    for (k, t) in known.iter().zip(&tallies) {
        println!(
            "  {}: {} rows, largest |delta| {:.3e}",
            k.class, t.rows, t.largest
        );
    }
    assert!(
        unknown.is_empty(),
        "{name}: {} rows of no known class:\n{report}",
        unknown.len()
    );
    for (k, t) in known.iter().zip(&tallies) {
        if let Some(bound) = k.bound {
            assert!(
                t.largest <= bound,
                "{name}: {} at {} past its recorded {bound}:\n{report}",
                k.class,
                t.largest
            );
        }
    }
    tallies
}

/// [`check`], and each sample of `opens` showed a mode on both sides (two sides that both
/// stay closed make no row).
pub(crate) fn check_opens(
    name: &str,
    report: &Report,
    known: &[Known],
    opens: &[&str],
) -> Vec<Tally> {
    for step in opens {
        assert!(
            report.shown_on_both(step),
            "{name}: no mode shown on both sides at {step}:\n{report}"
        );
    }
    check(name, report, known)
}

/// Whether `row`'s field is a map entry.
pub(crate) fn is_map(row: &Row) -> bool {
    row.field.starts_with("map[")
}

/// Whether `row`'s field is a tint channel.
pub(crate) fn is_tint(row: &Row) -> bool {
    row.field.starts_with("tint ")
}
