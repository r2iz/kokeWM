// SPDX-License-Identifier: GPL-3.0-or-later
//! The default package's golden (J-6301, after J-6226): the KIR1 the C# SDK's `IrBuilder`
//! records for the six effects of `Koke.Policy.Defaults` (zoom, zap, squeezimize, fade, slide and
//! crossfade, the wire fixture `effects-default`'s programs) is read, checked and solved by
//! koke-ir, weighs what the SDK's own weighted cost says, and gives, bit for bit, what the C#
//! reference evaluation of the same Build methods gives on a grid of inputs
//! (`testdata/effects-default-grid.txt`, in `effects-sdk-grid.txt`'s form).

mod effects_grid;

use effects_grid::{DEFAULT_FILE, cases_in, check_costs, compare_with_reference};

#[test]
fn the_grid_holds_the_six_default_effects() {
    let mut effects: Vec<String> = cases_in(DEFAULT_FILE)
        .iter()
        .map(|c| c.effect.clone())
        .collect();
    effects.dedup();
    assert_eq!(
        effects,
        ["zoom", "zap", "squeezimize", "fade", "slide", "crossfade"]
    );
}

#[test]
fn the_default_programs_are_checked_and_weigh_the_sdks_cost() {
    check_costs(&cases_in(DEFAULT_FILE));
}

#[test]
fn the_solver_gives_the_csharp_reference_values_of_the_default_effects_bit_for_bit() {
    let compared = compare_with_reference(&cases_in(DEFAULT_FILE));
    assert!(compared >= 10_000, "only {compared} values compared");
}
