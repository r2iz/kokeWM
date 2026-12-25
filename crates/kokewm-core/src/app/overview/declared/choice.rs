// SPDX-License-Identifier: GPL-3.0-or-later
//! How an open mode's choice moves (m7-plan 4.6; O3): kokeWM's fixed rules for the
//! `step`, `number` and `direction` actions over the source's items, each at a place (a
//! group grid's cell; the others' items on one row, in order).
//!
//! | Move | Rule |
//! |---|---|
//! | step `n` | `(choice + n) mod count` (round, as today's switcher), past the windows that hand their focus on ([`stepped`]) |
//! | number `n` | the item at cell `n − 1` row by row (holes counted: today's expo's keys 1–9); on a row, item `n − 1`; none on a hole or past the grid |
//! | direction | the item at the choice's place plus the direction's step (an edge's, or a corner's diagonal one: the user's answer U6, J-6694), on past holes along it to the next item (J-6687: today's expo stops on the empty tile and moves on at the next press; a choice is an item); none before the grid's edge, the choice stays (today's expo arrows) |
//!
//! A move over no item, or from a choice past the items, moves nothing. An item's INDEX is its
//! cell's number row by row over the grid's columns ([`index`]; on a row, its place), so a
//! frame lays a grid with holes out from INDEX, ROWS and COLUMNS as today's expo does.

use super::mode::{Action, Direction};

/// An item's place: a grid's cell (column, row), else its index on one row.
pub(crate) type Place = (i64, i64);

/// A move of the choice.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Move {
    Step(i32),
    Number(u32),
    Direction(Direction),
}

impl Move {
    /// The move `action` makes, if it moves the choice.
    pub(crate) fn of(action: Action) -> Option<Self> {
        match action {
            Action::Step(n) => Some(Self::Step(n)),
            Action::Number(n) => Some(Self::Number(n)),
            Action::Direction(d) => Some(Self::Direction(d)),
            _ => None,
        }
    }
}

/// The choice `by` moves `choice` to over items at `places` (column, row), if it moves it.
pub(crate) fn moved(choice: usize, by: Move, places: &[Place]) -> Option<usize> {
    let count = places.len();
    if count == 0 || choice >= count {
        return None;
    }
    let (columns, rows) = extent(places);
    let at = |cell: Place| places.iter().position(|&p| p == cell);
    let to = match by {
        Move::Step(n) => return stepped(choice, n, count, |_| false),
        Move::Number(n) => numbered(places, n)?,
        Move::Direction(direction) => {
            let (dx, dy) = direction.delta();
            let (mut x, mut y) = places[choice];
            loop {
                (x, y) = (x + dx, y + dy);
                if !(0..columns).contains(&x) || !(0..rows).contains(&y) {
                    return None;
                }
                if let Some(to) = at((x, y)) {
                    break to;
                }
            }
        }
    };
    (to != choice).then_some(to)
}

/// The item `n` steps lead to from `choice`, round `count` items and past those that `passes`
/// as if they were not there, if that is another one.
pub(crate) fn stepped(
    choice: usize,
    n: i32,
    count: usize,
    passes: impl Fn(usize) -> bool,
) -> Option<usize> {
    let stops: Vec<usize> = (0..count).filter(|&i| !passes(i)).collect();
    if stops.is_empty() || n == 0 {
        return None;
    }
    let before = stops.partition_point(|&i| i < choice);
    // From a choice that is no stop, the first step forward is to the next one.
    let from_a_stop = stops.get(before) == Some(&choice);
    let at = before as i64 + i64::from(n) - i64::from(!from_a_stop && n > 0);
    let to = stops[usize::try_from(at.rem_euclid(stops.len() as i64)).ok()?];
    (to != choice).then_some(to)
}

/// The index of the item at number `n` of `places`: cell `n − 1` row by row over the columns
/// they span (holes counted); none on a hole or past the grid.
pub(crate) fn numbered(places: &[Place], n: u32) -> Option<usize> {
    let (columns, _) = extent(places);
    let cell = i64::from(n).checked_sub(1).filter(|&c| c >= 0)?;
    places
        .iter()
        .position(|&p| p == (cell % columns, cell / columns))
}

/// The grid's columns and rows that `places` span (from 0).
fn extent(places: &[Place]) -> (i64, i64) {
    let columns = places.iter().map(|p| p.0 + 1).max().unwrap_or(0);
    let rows = places.iter().map(|p| p.1 + 1).max().unwrap_or(0);
    (columns.max(1), rows.max(1))
}

/// The INDEX of an item at `place` on a grid of `columns` columns: its cell's number row by
/// row (on a row: its place).
pub(crate) fn index(place: Place, columns: i64) -> f64 {
    (place.1 * columns + place.0) as f64
}

/// The INDEX of item `i` of the items at `places` ([`index`] over the columns they span; past
/// them, `i`).
pub(crate) fn index_of(places: &[Place], i: usize) -> f64 {
    places
        .get(i)
        .map_or(i as f64, |&place| index(place, extent(places).0))
}

/// The places of `count` items on one row (every source but a group grid).
pub(crate) fn row(count: usize) -> Vec<Place> {
    (0..count).map(|i| (i as i64, 0)).collect()
}
