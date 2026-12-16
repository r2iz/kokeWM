// SPDX-License-Identifier: GPL-3.0-or-later
//! The E0/E1 join (m7-plan 4.3): the KIR1 the C# SDK's `IrBuilder` records for its sample
//! effects (zoom, fade, zap and squeezimize, the wire fixture `effects-sdk`'s programs) is read,
//! checked and solved by koke-ir, weighs what the SDK's own weighted cost says, and gives, bit for
//! bit, what the C# reference evaluation of the same Build methods gives on a grid of inputs
//! (`testdata/effects-sdk-grid.txt`). None of these effects calls hypot (KIR1's own algorithm,
//! the same bits on both sides: `src/hypot.rs`, `testdata/hypot-bits.txt`). CX2-1's untaken
//! and untaken-swapped choose a finite value every frame over a start value that is not (the
//! rest's width over 0, 0 over 0): their start programs store it in a start output past the
//! driven values' places, which the seam does not watch, and the look gives the C# reference's
//! finite value.

mod effects_grid;

use effects_grid::{cases, check_costs, compare_with_reference};

#[test]
fn the_grid_holds_the_sample_effects() {
    let names: Vec<String> = cases().iter().map(|c| c.name()).collect();
    assert_eq!(
        names,
        [
            "zoom case 0",
            "fade case 0",
            "zap case 0",
            "squeezimize case 0",
            "squeezimize case 1",
            "untaken case 0",
            "untaken-swapped case 0"
        ]
    );
}

#[test]
fn the_sdks_programs_are_checked_and_weigh_the_sdks_cost() {
    check_costs(&cases());
}

#[test]
fn the_solver_gives_the_csharp_reference_values_bit_for_bit() {
    let compared = compare_with_reference(&cases());
    assert!(compared >= 6000, "only {compared} values compared");
}
