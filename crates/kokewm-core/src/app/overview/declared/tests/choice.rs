// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: how an open mode's choice moves (`declared::choice`): steps round the items, numbers,
//! and directions over the places, the corners' diagonal steps (the user's answer U6,
//! J-6694) included; a grid with holes numbers its cells and steps past its holes as today's
//! expo does (J-6687); the INDEX of an item at its place.

use super::super::choice::{Move, index, moved, row, stepped};
use super::super::mode::{Action, Direction};

/// A 3×2 grid, row by row: items 0 1 2 on row 0, 3 4 5 on row 1.
fn grid() -> Vec<(i64, i64)> {
    vec![(0, 0), (1, 0), (2, 0), (0, 1), (1, 1), (2, 1)]
}

/// ADR-035: a step goes past the items another has the focus of, from a stop or from one of
/// them, either way round.
#[test]
fn a_step_goes_past_what_it_may_not_stop_on() {
    // [dialog, its parent, other, another parent, its dialog]
    let passes = |i: usize| i == 1 || i == 3;
    for (from, by, to) in [
        (0, 1, Some(2)),
        (2, -1, Some(0)),
        (0, -1, Some(4)),
        (0, 2, Some(4)),
        (0, 3, None),
        (1, 1, Some(2)),
        (1, -1, Some(0)),
        (3, 2, Some(0)),
        (3, 0, None),
    ] {
        assert_eq!(stepped(from, by, 5, passes), to, "{from} by {by}");
    }
    assert_eq!(stepped(0, 1, 2, |_| true), None);
    assert_eq!(stepped(0, 1, 2, |i| i == 1), None, "no other");
}

#[test]
fn a_step_goes_round_the_items() {
    let places = row(4);
    assert_eq!(moved(0, Move::Step(1), &places), Some(1));
    assert_eq!(moved(3, Move::Step(1), &places), Some(0));
    assert_eq!(moved(0, Move::Step(-1), &places), Some(3));
    assert_eq!(moved(0, Move::Step(4), &places), None, "back where it was");
}

#[test]
fn a_number_chooses_its_item_and_none_past_the_count() {
    let places = row(3);
    assert_eq!(moved(0, Move::Number(3), &places), Some(2));
    assert_eq!(moved(0, Move::Number(4), &places), None);
    assert_eq!(moved(0, Move::Number(0), &places), None);
    assert_eq!(moved(2, Move::Number(3), &places), None, "already chosen");
}

#[test]
fn an_edge_s_direction_steps_to_its_neighbour_and_stops_at_the_grid_s_edges() {
    let g = grid();
    assert_eq!(moved(1, Move::Direction(Direction::Right), &g), Some(2));
    assert_eq!(moved(1, Move::Direction(Direction::Down), &g), Some(4));
    assert_eq!(moved(4, Move::Direction(Direction::Up), &g), Some(1));
    assert_eq!(moved(2, Move::Direction(Direction::Right), &g), None);
    assert_eq!(moved(0, Move::Direction(Direction::Up), &g), None);
    assert_eq!(moved(3, Move::Direction(Direction::Left), &g), None);
}

/// U6 (J-6694): a corner's direction steps diagonally; past the grid, the choice stays.
#[test]
fn a_corner_s_direction_steps_diagonally() {
    let g = grid();
    assert_eq!(moved(0, Move::Direction(Direction::DownRight), &g), Some(4));
    assert_eq!(moved(4, Move::Direction(Direction::UpLeft), &g), Some(0));
    assert_eq!(moved(4, Move::Direction(Direction::UpRight), &g), Some(2));
    assert_eq!(moved(1, Move::Direction(Direction::DownLeft), &g), Some(3));
    assert_eq!(moved(2, Move::Direction(Direction::DownRight), &g), None);
    assert_eq!(moved(3, Move::Direction(Direction::DownLeft), &g), None);
}

/// A grid with a hole (no cell at (1, 1)) at its edge: a direction into it stays (past the
/// hole is past the grid).
#[test]
fn a_direction_into_a_hole_at_the_edge_stays() {
    let g = vec![(0, 0), (1, 0), (0, 1)];
    assert_eq!(moved(1, Move::Direction(Direction::Down), &g), None);
    assert_eq!(moved(0, Move::Direction(Direction::DownRight), &g), None);
    assert_eq!(moved(1, Move::Direction(Direction::DownLeft), &g), Some(2));
}

/// J-6687: a 3×2 grid with holes at (1, 0), (0, 1) and (2, 1): a direction goes on past a hole
/// to the next cell with an item along it (today's expo stops on the empty tile and the next
/// press moves on: the choice is an item, so both presses are one here); past the grid's
/// edge, it stays.
#[test]
fn a_direction_goes_past_a_hole_to_the_next_item() {
    let g = vec![(0, 0), (2, 0), (1, 1)];
    assert_eq!(moved(0, Move::Direction(Direction::Right), &g), Some(1));
    assert_eq!(moved(1, Move::Direction(Direction::Left), &g), Some(0));
    assert_eq!(moved(0, Move::Direction(Direction::DownRight), &g), Some(2));
    assert_eq!(moved(1, Move::Direction(Direction::DownLeft), &g), Some(2));
    assert_eq!(
        moved(0, Move::Direction(Direction::Down), &g),
        None,
        "the edge"
    );
    assert_eq!(
        moved(2, Move::Direction(Direction::Right), &g),
        None,
        "the edge"
    );
}

/// J-6687: a grid numbers its cells row by row, holes too (today's expo's keys 1–9:
/// Wayfire's workspaces); a number on a hole or past the grid chooses nothing. On a row, the
/// numbers are the items'.
#[test]
fn a_number_names_a_grid_s_cell_row_by_row() {
    let g = vec![(0, 0), (2, 0), (1, 1)];
    assert_eq!(moved(1, Move::Number(1), &g), Some(0));
    assert_eq!(moved(0, Move::Number(3), &g), Some(1));
    assert_eq!(moved(0, Move::Number(5), &g), Some(2));
    assert_eq!(moved(0, Move::Number(2), &g), None, "a hole");
    assert_eq!(moved(0, Move::Number(4), &g), None, "a hole");
    assert_eq!(moved(0, Move::Number(7), &g), None, "past the grid");
    let r = row(3);
    assert_eq!(moved(0, Move::Number(3), &r), Some(2));
    assert_eq!(moved(0, Move::Number(4), &r), None);
}

/// J-6687: an item's INDEX is its cell's number row by row on a grid of `columns` (holes
/// counted: a frame lays its tile out from INDEX, ROWS and COLUMNS as today's expo does), and
/// its place on a row.
#[test]
fn an_item_s_index_is_its_cell_s_number() {
    let g = [(0, 0), (2, 0), (1, 1)];
    let indices: Vec<f64> = g.iter().map(|&p| index(p, 3)).collect();
    assert_eq!(indices, [0.0, 2.0, 4.0]);
    let r = row(3);
    let indices: Vec<f64> = r.iter().map(|&p| index(p, 3)).collect();
    assert_eq!(indices, [0.0, 1.0, 2.0]);
}

/// On a row, the vertical and diagonal directions move nothing; nor does any move over no
/// item or from a choice past them.
#[test]
fn a_row_moves_left_and_right_alone() {
    let r = row(3);
    assert_eq!(moved(1, Move::Direction(Direction::Left), &r), Some(0));
    assert_eq!(moved(1, Move::Direction(Direction::Up), &r), None);
    assert_eq!(moved(1, Move::Direction(Direction::DownRight), &r), None);
    assert_eq!(moved(0, Move::Step(1), &[]), None);
    assert_eq!(moved(5, Move::Step(1), &r), None);
}

#[test]
fn only_the_moving_actions_move() {
    assert_eq!(Move::of(Action::Step(-1)), Some(Move::Step(-1)));
    assert_eq!(
        Move::of(Action::Direction(Direction::UpLeft)),
        Some(Move::Direction(Direction::UpLeft))
    );
    assert_eq!(Move::of(Action::ShowGroup), None);
    assert_eq!(Move::of(Action::Custom(1)), None);
}
