// SPDX-License-Identifier: GPL-3.0-or-later
use crate::rect::Rect;
use crate::space::GlobalLogical;

/// Why a set of output rectangles is not a valid desktop layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum LayoutError {
    /// An output has zero width or height.
    #[error("output {index} has an empty rectangle")]
    EmptyOutput {
        /// Index of the offending output.
        index: usize,
    },
    /// Two outputs overlap (including exact duplicates).
    #[error("outputs {first} and {second} overlap")]
    Overlap {
        /// The lower index of the pair.
        first: usize,
        /// The higher index of the pair.
        second: usize,
    },
    /// An output cannot be reached from output 0 through shared edges.
    #[error("output {index} is not connected to the rest of the layout")]
    Disconnected {
        /// The lowest index of an unreachable output.
        index: usize,
    },
}

/// Checks that outputs are non-empty, pairwise non-overlapping, and connected,
/// where two outputs are neighbours when they share an edge of positive length
/// (touching only at a corner does not connect them). An empty list is valid.
pub fn validate_layout(outputs: &[Rect<i32, GlobalLogical>]) -> Result<(), LayoutError> {
    if let Some(index) = outputs.iter().position(Rect::is_empty) {
        return Err(LayoutError::EmptyOutput { index });
    }
    for (first, a) in outputs.iter().enumerate() {
        if let Some(offset) = outputs[first + 1..].iter().position(|b| a.intersects(b)) {
            return Err(LayoutError::Overlap {
                first,
                second: first + 1 + offset,
            });
        }
    }

    let mut reached = vec![false; outputs.len()];
    let mut pending: Vec<usize> = outputs.first().map(|_| 0).into_iter().collect();
    while let Some(i) = pending.pop() {
        if std::mem::replace(&mut reached[i], true) {
            continue;
        }
        pending.extend(
            (0..outputs.len()).filter(|&j| !reached[j] && share_edge(&outputs[i], &outputs[j])),
        );
    }
    match reached.iter().position(|r| !r) {
        Some(index) => Err(LayoutError::Disconnected { index }),
        None => Ok(()),
    }
}

/// Whether two non-overlapping rectangles touch along an edge of positive length.
fn share_edge(a: &Rect<i32, GlobalLogical>, b: &Rect<i32, GlobalLogical>) -> bool {
    let rows_overlap = a.top().max(b.top()) < a.bottom().min(b.bottom());
    let columns_overlap = a.left().max(b.left()) < a.right().min(b.right());
    let side_by_side = a.right() == b.left() || b.right() == a.left();
    let stacked = a.bottom() == b.top() || b.bottom() == a.top();
    (side_by_side && rows_overlap) || (stacked && columns_overlap)
}
