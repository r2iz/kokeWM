// SPDX-License-Identifier: GPL-3.0-or-later
//! How far what lies over a glass goes on from a line that parts of the glass end on ([`Over`]):
//! the parts may go that far under it, and no gap beside it is filled.
//!
//! The rectangles over the glass are cut into bands once for each axis, and each line looks up
//! what the bands beside it cover: a client's rectangles cost as many lines, not as many times
//! what lies over them.

use koke_geom::{OutputPhysical, Rect};

/// What lies over a box where nothing is left of it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Over {
    /// Something everywhere (a client's hole).
    Everywhere,
    /// Rectangles, cut into columns and into rows.
    Rects { columns: Bands, rows: Bands },
}

/// Which way from a line.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Toward {
    /// To greater values: to its right, below it.
    After,
    Before,
}

/// The bands between the edges of rectangles along one axis, and what the rectangles cover of the
/// other axis in each: spans in order that do not touch.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Bands {
    edges: Vec<f64>,
    /// Where each band's spans end in `spans`.
    ends: Vec<usize>,
    spans: Vec<[f64; 2]>,
}

impl Over {
    pub(super) fn of(rects: impl IntoIterator<Item = Rect<f64, OutputPhysical>>) -> Self {
        let rects = rects.into_iter().filter(|r| !r.is_empty());
        let (columns, rows) = rects
            .map(|r| ([r.left(), r.right()], [r.top(), r.bottom()]))
            .map(|(x, y)| ([x, y], [y, x]))
            .unzip();
        Self::Rects {
            columns: Bands::of(columns),
            rows: Bands::of(rows),
        }
    }

    /// How far it goes on without a break from the vertical line at `x` over all of `spans` of
    /// the line, at most `most`.
    pub(super) fn past_column(
        &self,
        x: f64,
        toward: Toward,
        spans: impl Iterator<Item = [f64; 2]> + Clone,
        most: f64,
    ) -> f64 {
        match self {
            Self::Everywhere => most,
            Self::Rects { columns, .. } => columns.go_on(x, toward, spans, most),
        }
    }

    /// As [`Self::past_column`], from the horizontal line at `y`.
    pub(super) fn past_row(
        &self,
        y: f64,
        toward: Toward,
        spans: impl Iterator<Item = [f64; 2]> + Clone,
        most: f64,
    ) -> f64 {
        match self {
            Self::Everywhere => most,
            Self::Rects { rows, .. } => rows.go_on(y, toward, spans, most),
        }
    }
}

impl Bands {
    /// The bands of `rects`, each what it covers of this axis and of the other.
    fn of(mut rects: Vec<[[f64; 2]; 2]>) -> Self {
        let by = |[across, along]: &[[f64; 2]; 2]| [along[0], along[1], across[0], across[1]];
        rects.sort_unstable_by(|a, b| {
            let pairs = by(a).into_iter().zip(by(b));
            let ordered = pairs.map(|(a, b)| a.total_cmp(&b));
            ordered.fold(std::cmp::Ordering::Equal, std::cmp::Ordering::then)
        });
        rects.dedup();
        let mut edges: Vec<f64> = rects.iter().flat_map(|[across, _]| *across).collect();
        edges.sort_unstable_by(f64::total_cmp);
        edges.dedup();
        let (mut ends, mut spans) = (Vec::with_capacity(edges.len()), Vec::<[f64; 2]>::new());
        for [from, to] in edges.array_windows() {
            let first = spans.len();
            for [across, along] in &rects {
                if across[0] > *from || across[1] < *to {
                    continue;
                }
                match spans[first..].last_mut() {
                    Some(last) if along[0] <= last[1] => last[1] = last[1].max(along[1]),
                    _ => spans.push(*along),
                }
            }
            ends.push(spans.len());
        }
        Self { edges, ends, spans }
    }

    /// What is covered in band `band`.
    fn covered(&self, band: usize) -> &[[f64; 2]] {
        let first = band.checked_sub(1).map_or(0, |before| self.ends[before]);
        &self.spans[first..self.ends[band]]
    }

    fn go_on(
        &self,
        line: f64,
        toward: Toward,
        spans: impl Iterator<Item = [f64; 2]> + Clone,
        most: f64,
    ) -> f64 {
        let holds = |band: usize| {
            let covered = self.covered(band);
            spans.clone().all(|[from, to]| {
                let after = covered.partition_point(|span| span[0] <= from);
                from >= to || after > 0 && to <= covered[after - 1][1]
            })
        };
        let mut reached = 0.0;
        match toward {
            Toward::After => {
                let next = self.edges.partition_point(|&edge| edge <= line);
                for band in next.saturating_sub(1)..self.ends.len() {
                    if next == 0 || reached >= most || !holds(band) {
                        break;
                    }
                    reached = self.edges[band + 1] - line;
                }
            }
            Toward::Before => {
                let next = self.edges.partition_point(|&edge| edge < line);
                for band in (0..next.min(self.ends.len())).rev() {
                    if next == self.edges.len() || reached >= most || !holds(band) {
                        break;
                    }
                    reached = line - self.edges[band];
                }
            }
        }
        reached.min(most)
    }
}

#[cfg(test)]
mod tests;
