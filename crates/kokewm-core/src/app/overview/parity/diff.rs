// SPDX-License-Identifier: GPL-3.0-or-later
//! The comparison of two copies (the parity tool's): what differs comes out as rows of a
//! table, each a step, a node, a field, the Rust mode's value, the declared mode's and their
//! difference.
//!
//! | Field | Equal when |
//! |---|---|
//! | a sample | at least one compared: a report of none does not pass |
//! | the phase, what was asked, a hit's probe and answer, the count of outputs and of hits | the same (what one side has alone is a row, not left out) |
//! | the mode's path | today's Rust mode (or none) on the Rust side, a declared one (or none) on the declared side: a declared side that shows today's mode (its mode not taken) is a row, not a pass |
//! | a part | drawn on both sides (a part is what it shows, and the how-manyth of those it is) |
//! | a map entry | finite on both sides and within [`Tolerances::map`] (the gate's 1e-6: today's L0 prism's and expo's) |
//! | the windows in place | the same windows named and the same one in front; each window's alpha finite on both sides and within [`Tolerances::tint`] (1e-9); on each output, the same windows drawn below their whole alpha, each within it |
//! | a tint channel, the background | finite on both sides and within [`Tolerances::tint`] (1e-9) |
//! | the order | two parts whose bounds overlap on either side are in the same order on both (a painter's algorithm: where they do not overlap, their order shows nothing) |

use std::collections::BTreeMap;

use super::copy::{Copy, InPlaceCopy, OutputCopy, Part, Shows};

/// The gate's tolerances (m7-plan 7's O row).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Tolerances {
    /// On a homography's entry.
    pub(crate) map: f64,
    /// On a tint's channel, the background's, an alpha in place.
    pub(crate) tint: f64,
}

/// m7-plan 7's O row: a map 1e-6, a tint 1e-9.
pub(crate) const GATE: Tolerances = Tolerances {
    map: 1e-6,
    tint: 1e-9,
};

/// One difference.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub(crate) step: String,
    pub(crate) node: String,
    pub(crate) field: String,
    pub(crate) rust: String,
    pub(crate) declared: String,
    /// `declared − rust`, for a number.
    pub(crate) delta: Option<f64>,
}

/// What a run found: the samples compared and every difference.
#[derive(Clone, Debug, Default)]
pub(crate) struct Report {
    pub(crate) samples: usize,
    pub(crate) rows: Vec<Row>,
    /// The samples at which both sides showed a mode (a phase, or fx's windows in place).
    shown_on_both: Vec<String>,
}

impl Report {
    /// Whether it compared a sample, and the two sides were the same at every one.
    pub(crate) fn passes(&self) -> bool {
        self.samples > 0 && self.rows.is_empty()
    }

    /// Whether both sides showed a mode at sample `step`.
    pub(crate) fn shown_on_both(&self, step: &str) -> bool {
        self.shown_on_both.iter().any(|s| s == step)
    }

    /// The rows of `field` at `step`.
    pub(crate) fn rows_of(&self, step: &str, field: &str) -> Vec<&Row> {
        (self.rows.iter())
            .filter(|r| r.step == step && r.field == field)
            .collect()
    }

    /// Compares the copies of sample `step` within `tolerances`.
    pub(crate) fn compare(
        &mut self,
        step: &str,
        rust: &Copy,
        declared: &Copy,
        tolerances: Tolerances,
    ) {
        self.samples += 1;
        let shows = |copy: &Copy| copy.phase != "inactive" || copy.in_place.is_some();
        if shows(rust) && shows(declared) {
            self.shown_on_both.push(step.to_owned());
        }
        let mut rows = Rows {
            step,
            rows: &mut self.rows,
        };
        rows.same("mode", "phase", &rust.phase, &declared.phase);
        if rust.declared == Some(true) || declared.declared == Some(false) {
            rows.push(
                "mode",
                "path",
                path(rust.declared).to_owned(),
                path(declared.declared).to_owned(),
                None,
            );
        }
        rows.same(
            "policy",
            "asked",
            &rust.asked.join("; "),
            &declared.asked.join("; "),
        );
        match (&rust.in_place, &declared.in_place) {
            (Some(a), Some(b)) => {
                let front = |p: &InPlaceCopy| p.front.clone().unwrap_or_else(|| "-".to_owned());
                rows.same("in place", "front", &front(a), &front(b));
                let names = |p: &InPlaceCopy| {
                    (p.alphas.iter().map(|(n, _)| n.as_str()))
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                rows.same("in place", "windows", &names(a), &names(b));
                for ((name, x), (other, y)) in a.alphas.iter().zip(&b.alphas) {
                    if name == other {
                        rows.number("in place", name, *x, *y, tolerances.tint);
                    }
                }
            }
            (a, b) => rows.same("in place", "shown", &format!("{a:?}"), &format!("{b:?}")),
        }
        let count = |n: usize| n.to_string();
        rows.same(
            "outputs",
            "count",
            &count(rust.outputs.len()),
            &count(declared.outputs.len()),
        );
        for (i, (a, b)) in rust.outputs.iter().zip(&declared.outputs).enumerate() {
            output(&mut rows, i, a, b, tolerances);
        }
        rows.same(
            "hits",
            "count",
            &count(rust.hits.len()),
            &count(declared.hits.len()),
        );
        for ((at, a), (at_b, b)) in rust.hits.iter().zip(&declared.hits) {
            let node = format!("hit ({}, {})", at.0, at.1);
            rows.same(&node, "probe", &format!("{at:?}"), &format!("{at_b:?}"));
            rows.same(&node, "hover", &a.hover, &b.hover);
            rows.same(&node, "click", &a.click, &b.click);
        }
    }
}

impl std::fmt::Display for Report {
    /// The table: step | node | field | Rust | declared | delta.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "{} samples, {} differences",
            self.samples,
            self.rows.len()
        )?;
        if self.rows.is_empty() {
            return Ok(());
        }
        writeln!(f, "| step | node | field | Rust | declared | delta |")?;
        writeln!(f, "|---|---|---|---|---|---|")?;
        for r in &self.rows {
            let delta = r.delta.map_or_else(String::new, |d| format!("{d:+.3e}"));
            writeln!(
                f,
                "| {} | {} | {} | {} | {} | {} |",
                r.step, r.node, r.field, r.rust, r.declared, delta
            )?;
        }
        Ok(())
    }
}

/// The rows of one sample.
struct Rows<'a> {
    step: &'a str,
    rows: &'a mut Vec<Row>,
}

impl Rows<'_> {
    fn push(
        &mut self,
        node: &str,
        field: &str,
        rust: String,
        declared: String,
        delta: Option<f64>,
    ) {
        self.rows.push(Row {
            step: self.step.to_owned(),
            node: node.to_owned(),
            field: field.to_owned(),
            rust,
            declared,
            delta,
        });
    }

    /// A row when `a` and `b` differ.
    fn same(&mut self, node: &str, field: &str, a: &str, b: &str) {
        if a != b {
            self.push(node, field, a.to_owned(), b.to_owned(), None);
        }
    }

    /// A row when `a` and `b` are further apart than `within`, or either is not finite (the
    /// same NaN or infinity on both sides too: a number the gate cannot hold).
    fn number(&mut self, node: &str, field: &str, a: f64, b: f64, within: f64) {
        let delta = b - a;
        let near = a.is_finite() && b.is_finite() && delta.abs() <= within;
        if !near {
            self.push(node, field, format!("{a}"), format!("{b}"), Some(delta));
        }
    }
}

/// The kind of mode a side shows ([`Copy::declared`]).
fn path(declared: Option<bool>) -> &'static str {
    match declared {
        Some(true) => "declared",
        Some(false) => "today's",
        None => "-",
    }
}

/// A part's key: what it shows, and the how-manyth of those it is (nearest first).
fn keyed(parts: &[Part]) -> BTreeMap<(Shows, usize), usize> {
    let mut seen: BTreeMap<Shows, usize> = BTreeMap::new();
    let mut keys = BTreeMap::new();
    for (at, part) in parts.iter().enumerate() {
        let n = seen.entry(part.shows.clone()).or_default();
        keys.insert((part.shows.clone(), *n), at);
        *n += 1;
    }
    keys
}

fn overlap(a: Option<[f64; 4]>, b: Option<[f64; 4]>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3],
        // A part whose corners do not map may be anywhere.
        _ => true,
    }
}

/// The rows of output `i` (the module's table).
fn output(rows: &mut Rows<'_>, i: usize, a: &OutputCopy, b: &OutputCopy, t: Tolerances) {
    let at = |node: &str| format!("o{i} {node}");
    match (a.background, b.background) {
        (Some(x), Some(y)) => {
            for (c, name) in ["r", "g", "b", "a"].iter().enumerate() {
                rows.number(&at("background"), name, x[c], y[c], t.tint);
            }
        }
        (x, y) => rows.same(
            &at("background"),
            "drawn",
            &format!("{x:?}"),
            &format!("{y:?}"),
        ),
    }
    let dimmed = |c: &OutputCopy| {
        (c.dimmed.iter().map(|(n, _)| n.as_str()))
            .collect::<Vec<_>>()
            .join(" ")
    };
    rows.same(&at("in place"), "dimmed", &dimmed(a), &dimmed(b));
    if dimmed(a) == dimmed(b) {
        for ((window, x), (_, y)) in a.dimmed.iter().zip(&b.dimmed) {
            rows.number(&at("in place"), window, *x, *y, t.tint);
        }
    }
    let (ka, kb) = (keyed(&a.parts), keyed(&b.parts));
    let name = |(shows, n): &(Shows, usize)| at(&format!("{shows} #{n}"));
    let mut matched = Vec::new();
    for (key, &ia) in &ka {
        match kb.get(key) {
            Some(&ib) => matched.push((key.clone(), ia, ib)),
            None => rows.same(&name(key), "part", "drawn", "-"),
        }
    }
    for key in kb.keys().filter(|k| !ka.contains_key(*k)) {
        rows.same(&name(key), "part", "-", "drawn");
    }
    matched.sort_by_key(|&(_, ia, _)| ia);
    for (key, ia, ib) in &matched {
        let (pa, pb) = (&a.parts[*ia], &b.parts[*ib]);
        for r in 0..3 {
            for c in 0..3 {
                let field = format!("map[{r}][{c}]");
                rows.number(&name(key), &field, pa.map[r][c], pb.map[r][c], t.map);
            }
        }
        for (c, channel) in ["tint r", "tint g", "tint b", "tint a"].iter().enumerate() {
            rows.number(&name(key), channel, pa.tint[c], pb.tint[c], t.tint);
        }
    }
    for (x, (kx, ax, bx)) in matched.iter().enumerate() {
        for (ky, ay, by) in &matched[x + 1..] {
            let covers = overlap(a.parts[*ax].bounds, a.parts[*ay].bounds)
                || overlap(b.parts[*bx].bounds, b.parts[*by].bounds);
            if covers && (ax < ay) != (bx < by) {
                let over = |first: bool| {
                    if first {
                        format!("{} over {}", kx.0, ky.0)
                    } else {
                        format!("{} over {}", ky.0, kx.0)
                    }
                };
                rows.push(
                    &format!("{} / {}", name(kx), name(ky)),
                    "order",
                    over(ax < ay),
                    over(bx < by),
                    None,
                );
            }
        }
    }
}
