// SPDX-License-Identifier: GPL-3.0-or-later
//! The 3D LUT an output's correction is baked into (ADR-048).

use std::sync::LazyLock;

use koke_color::{ColorError, Lut3, tetrahedral};
use proptest::prelude::*;

static IDENTITY: LazyLock<Lut3> = LazyLock::new(|| Lut3::bake(65, |rgb| rgb).unwrap());

/// A 16-bit step of a node.
const STEP: f64 = 1.0 / 65535.0;

fn close(a: [f64; 3], b: [f64; 3], tolerance: f64) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= tolerance)
}

#[test]
fn a_lut_has_two_to_sixty_five_nodes_an_axis() {
    for size in [0, 1, 66] {
        assert_eq!(
            Lut3::bake(size, |rgb| rgb),
            Err(ColorError::LutSize(size)),
            "{size}"
        );
    }
    for size in [2, 17, 65] {
        assert_eq!(Lut3::bake(size, |rgb| rgb).unwrap().size(), size);
    }
}

/// The order of the nodes is that of a .cube file's lines, and of the rows of the GPU's image.
#[test]
fn the_nodes_run_along_red_then_green_then_blue() {
    let lut = Lut3::bake(2, |[r, g, b]| [r, g, b]).unwrap();
    let full = u16::MAX;
    let nodes: Vec<_> = lut.nodes().collect();
    assert_eq!(nodes.len(), 8);
    assert_eq!(nodes[1], [full, 0, 0]);
    assert_eq!(nodes[2], [0, full, 0]);
    assert_eq!(nodes[4], [0, 0, full]);
    assert_eq!(nodes[7], [full; 3]);
}

#[test]
fn a_baked_value_outside_the_signal_is_clamped_and_nan_is_black() {
    let lut = Lut3::bake(2, |[r, ..]| [r * 3.0 - 1.0, f64::NAN, f64::INFINITY]).unwrap();
    assert_eq!(lut.apply([0.0; 3]), [0.0, 0.0, 1.0]);
    assert_eq!(lut.apply([1.0; 3]), [1.0, 0.0, 1.0]);
}

#[test]
fn a_signal_outside_the_range_is_clamped_and_nan_is_black() {
    let lut = Lut3::bake(17, |rgb| rgb).unwrap();
    assert_eq!(lut.apply([-1.0, 2.0, f64::NAN]), [0.0, 1.0, 0.0]);
}

/// Exchanging two channels and a gray are linear in each tetrahedron: no error but the nodes'
/// rounding.
#[test]
fn a_linear_map_is_exact_between_the_nodes() {
    let swap = Lut3::bake(9, |[r, g, b]| [b, r, g]).unwrap();
    let rgb = [0.11, 0.52, 0.93];
    assert!(close(swap.apply(rgb), [0.93, 0.11, 0.52], STEP));
}

/// Along the gray diagonal a tetrahedron's interpolation reads the two gray nodes alone:
/// a LUT that keeps grays neutral keeps them so between its nodes, which a trilinear one
/// does not.
#[test]
fn grays_read_gray_nodes_only() {
    let sizes = [5; 3];
    let gray = tetrahedral(sizes, [0.4; 3], |[r, g, b]| {
        assert!(r == g && g == b, "reads the node {r} {g} {b}");
        [0.0; 3]
    });
    assert_eq!(gray, [0.0; 3]);
}

/// The axes of an ICC profile's table may have different numbers of nodes, and one of a
/// single node is constant.
#[test]
fn a_table_may_have_other_sizes_an_axis() {
    let at = |[r, g, b]: [usize; 3]| {
        assert!(r < 3 && g < 5 && b < 1, "outside the table: {r} {g} {b}");
        [r as f64 / 2.0, g as f64 / 4.0, 0.25]
    };
    for rgb in [[0.0; 3], [1.0; 3], [0.3, 0.8, 0.5]] {
        let [r, g, b] = tetrahedral([3, 5, 1], rgb, at);
        assert!(close([r, g, b], [rgb[0], rgb[1], 0.25], 1e-12), "{rgb:?}");
    }
}

#[test]
fn only_a_lut_that_changes_nothing_is_the_identity() {
    for size in [2, 33, 64, 65] {
        assert!(Lut3::bake(size, |rgb| rgb).unwrap().is_identity(), "{size}");
        // Six decimals, as .cube files have.
        let decimals = |v: f64| (v * 1e6).round() / 1e6;
        let written = Lut3::bake(size, |rgb| rgb.map(decimals)).unwrap();
        assert!(written.is_identity(), "{size}");
    }
    let changed = Lut3::bake(33, |[r, g, b]| {
        [r, g, if b > 0.99 && r == 0.0 { b - 3e-5 } else { b }]
    });
    assert!(!changed.unwrap().is_identity());
}

/// The cursor plane's pixels: straight colors go through the LUT, opaque ones as the encode
/// takes them there, and a pixel without light stays so.
#[test]
fn premultiplied_pixels_are_corrected_by_their_straight_color() {
    let lut = Lut3::bake(17, |[r, g, b]| [b, g * 0.5, r]).unwrap();
    let mut pixels = [
        [10, 200, 30, 255], // opaque: B, G, R, A
        [0, 0, 0, 0],
        [0, 64, 128, 128], // half: straight G 0.5, R 1
    ]
    .concat();
    lut.apply_argb8888(&mut pixels);
    assert_eq!(pixels, [30, 100, 10, 255, 0, 0, 0, 0, 128, 32, 0, 128]);
}

/// What a pixel's colors are over its alpha (all of them, at alpha 0) only adds light: the LUT
/// makes of it what it makes of that light on black, over what it makes of black.
#[test]
fn light_over_a_pixels_alpha_is_corrected_as_light() {
    let lut = Lut3::bake(17, |[r, g, b]| [b, 0.2 + g * 0.5, r]).unwrap();
    let mut pixels = [[10, 40, 30, 0], [200, 100, 100, 100]].concat();
    lut.apply_argb8888(&mut pixels);
    assert_eq!(pixels, [30, 20, 10, 0, 100, 70, 200, 100]);

    let white = Lut3::bake(2, |_| [1.0; 3]).unwrap();
    let mut pixels = [[9, 9, 9, 0], [200, 200, 200, 100]].concat();
    white.apply_argb8888(&mut pixels);
    assert_eq!(pixels, [0, 0, 0, 0, 100, 100, 100, 100], "none over black");
}

proptest! {
    #[test]
    fn the_identity_changes_nothing(r in 0.0..=1.0, g in 0.0..=1.0, b in 0.0..=1.0) {
        prop_assert!(close(IDENTITY.apply([r, g, b]), [r, g, b], STEP));
    }

    /// Every result lies among the nodes' values, whatever the signal.
    #[test]
    fn a_result_stays_within_its_nodes(rgb in prop::array::uniform3(any::<f64>())) {
        let lut = Lut3::bake(4, |[r, g, b]| [0.2 + 0.5 * r * g, 0.3 + 0.1 * b, 0.7 - 0.7 * g]);
        let [r, g, b] = lut.unwrap().apply(rgb);
        prop_assert!((0.2 - STEP..=0.7 + STEP).contains(&r));
        prop_assert!((0.3 - STEP..=0.4 + STEP).contains(&g));
        prop_assert!((0.0..=0.7 + STEP).contains(&b));
    }
}
