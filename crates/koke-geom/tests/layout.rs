// SPDX-License-Identifier: GPL-3.0-or-later
use koke_geom::{GlobalLogical, LayoutError, Rect, validate_layout};

fn r(l: i32, t: i32, rr: i32, b: i32) -> Rect<i32, GlobalLogical> {
    Rect::from_edges(l, t, rr, b).unwrap()
}

#[test]
fn no_outputs_is_valid() {
    assert_eq!(validate_layout(&[]), Ok(()));
}

#[test]
fn single_output_is_valid() {
    assert_eq!(validate_layout(&[r(0, 0, 1920, 1080)]), Ok(()));
}

#[test]
fn side_by_side_and_partially_offset_outputs_are_valid() {
    let outs = [
        r(0, 0, 1920, 1080),
        r(1920, 500, 3200, 1524),
        r(-1280, -200, 0, 800),
        r(0, -768, 1024, 0),
    ];
    assert_eq!(validate_layout(&outs), Ok(()));
}

#[test]
fn chain_connectivity_is_transitive() {
    let outs = [r(0, 0, 10, 10), r(20, 0, 30, 10), r(10, 0, 20, 10)];
    assert_eq!(validate_layout(&outs), Ok(()));
}

#[test]
fn empty_output_is_rejected() {
    let outs = [r(0, 0, 10, 10), r(10, 0, 10, 10)];
    assert_eq!(
        validate_layout(&outs),
        Err(LayoutError::EmptyOutput { index: 1 })
    );
}

#[test]
fn overlap_is_rejected() {
    let outs = [r(0, 0, 10, 10), r(9, 0, 19, 10)];
    assert_eq!(
        validate_layout(&outs),
        Err(LayoutError::Overlap {
            first: 0,
            second: 1
        })
    );
}

#[test]
fn duplicate_is_rejected_as_overlap() {
    let outs = [r(0, 0, 10, 10), r(10, 0, 20, 10), r(0, 0, 10, 10)];
    assert_eq!(
        validate_layout(&outs),
        Err(LayoutError::Overlap {
            first: 0,
            second: 2
        })
    );
}

#[test]
fn gap_is_disconnected() {
    let outs = [r(0, 0, 10, 10), r(11, 0, 21, 10)];
    assert_eq!(
        validate_layout(&outs),
        Err(LayoutError::Disconnected { index: 1 })
    );
}

#[test]
fn corner_only_contact_is_disconnected() {
    let outs = [r(0, 0, 10, 10), r(10, 10, 20, 20)];
    assert_eq!(
        validate_layout(&outs),
        Err(LayoutError::Disconnected { index: 1 })
    );
}

#[test]
fn disconnected_island_is_reported() {
    let outs = [
        r(0, 0, 10, 10),
        r(100, 0, 110, 10),
        r(10, 0, 20, 10),
        r(110, 0, 120, 10),
    ];
    assert_eq!(
        validate_layout(&outs),
        Err(LayoutError::Disconnected { index: 1 })
    );
}
