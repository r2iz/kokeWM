// SPDX-License-Identifier: GPL-3.0-or-later
//! `.cube` files, as [`CubeLut`] reads them and [`Correction`] bakes them.

use koke_correction::{BakeError, Correction, CubeError, CubeLineProblem, CubeLut, IccProfile};
use proptest::prelude::*;

/// A `.cube` file of `size` nodes an axis, each node taken to what `f` makes of it, with
/// `head` before its size.
fn cube(head: &str, size: usize, f: impl Fn([f64; 3]) -> [f64; 3]) -> String {
    use std::fmt::Write as _;
    let mut text = format!("{head}LUT_3D_SIZE {size}\n");
    let at = |i: usize| i as f64 / (size - 1) as f64;
    for i in 0..size.pow(3) {
        let [r, g, b] = f([at(i % size), at(i / size % size), at(i / size / size)]);
        writeln!(text, "{r:.6} {g:.6} {b:.6}").unwrap();
    }
    text
}

fn read(text: &str) -> CubeLut {
    CubeLut::parse(text.as_bytes()).unwrap()
}

fn problem(text: &str) -> CubeError {
    CubeLut::parse(text.as_bytes()).unwrap_err()
}

fn at_line(line: usize, problem: CubeLineProblem) -> CubeError {
    CubeError::Line { line, problem }
}

/// `look` alone.
fn alone(look: CubeLut) -> Correction {
    Correction {
        look: Some(look),
        profile: None,
    }
}

fn near(value: [f64; 3], expected: [f64; 3], most: f64) -> bool {
    (0..3).all(|c| (value[c] - expected[c]).abs() <= most)
}

/// Swaps red and blue, and halves green.
fn swap(rgb: [f64; 3]) -> [f64; 3] {
    [rgb[2], rgb[1] / 2.0, rgb[0]]
}

#[test]
fn a_table_runs_through_red_first() {
    let lut = read(&cube("", 2, swap));
    for rgb in [[0.25, 0.5, 1.0], [1.0, 0.0, 0.0], [0.0; 3], [0.1, 0.9, 0.3]] {
        let made = lut.apply(rgb);
        assert!(near(made, swap(rgb), 1e-9), "{rgb:?}: {made:?}");
    }
}

#[test]
fn what_programs_write_around_a_table_is_read() {
    let mut resolve =
        b"\xef\xbb\xbfTITLE \"Caf\xe9 # LUT_1D_SIZE 4\"\r\n# made by hand\r\n\r\n".to_vec();
    resolve.extend(
        cube("LUT_3D_INPUT_RANGE 0.0 1.0\n", 2, swap)
            .replace('\n', "\r\n")
            .replace("0.500000", "\t 5e-1 ")
            .into_bytes(),
    );
    let photoshop = cube(
        "DOMAIN_MIN 0.0 0.0 0.0\nDOMAIN_MAX 1.0 1.0 1.0\n#data\n",
        2,
        swap,
    );
    for bytes in [&resolve[..], photoshop.trim_end().as_bytes()] {
        let lut = CubeLut::parse(bytes).unwrap();
        assert!(near(lut.apply([0.25, 0.5, 1.0]), [1.0, 0.25, 0.25], 1e-9));
    }
}

#[test]
fn a_domain_stretches_the_table_over_its_own_range() {
    let table = "0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
    let domain = "DOMAIN_MIN 0 0 -1\nDOMAIN_MAX 2 0.5 1\nLUT_3D_SIZE 2\n";
    let lut = read(&format!("{domain}{table}"));
    assert!(near(lut.apply([0.5, 0.25, 0.0]), [0.25, 0.5, 0.5], 1e-9));
    assert!(
        near(lut.apply([1.0, 0.75, 1.0]), [0.5, 1.0, 1.0], 1e-9),
        "past the domain, its end holds"
    );

    let range = read(&format!("LUT_3D_SIZE 2\nLUT_3D_INPUT_RANGE 0 4\n{table}"));
    assert!(near(range.apply([1.0, 0.5, 0.0]), [0.25, 0.125, 0.0], 1e-9));
}

#[test]
fn a_file_that_is_no_3d_lut_says_why() {
    let row = "0 0 0\n";
    assert_eq!(problem(""), CubeError::NoSize);
    assert_eq!(problem(row), CubeError::NoSize);
    for head in ["", "LUT_3D_SIZE 2\n"] {
        assert_eq!(
            problem(&format!("{head}LUT_1D_SIZE 2\n0 0 0\n1 1 1\n")),
            CubeError::OneDimensional
        );
    }
    for size in ["1", "257", "-2", "2.5", "2 2", "", "99999999999999999999"] {
        assert_eq!(
            problem(&format!("# a size\nLUT_3D_SIZE {size}\n{row}")),
            at_line(2, CubeLineProblem::Size),
            "{size:?}"
        );
    }
    for (found, rows) in [(0, 0), (7, 7), (9, 9)] {
        assert_eq!(
            problem(&format!("LUT_3D_SIZE 2\n{}", row.repeat(rows))),
            CubeError::Colors { needed: 8, found }
        );
    }
    for bad in [
        "0 0",
        "0 0 0 0",
        "0 0 0,5",
        "0 0 -inf",
        "0 0 1e999",
        "0 0 1e39",
        "0 0 0x1",
        "0 0 nan",
    ] {
        assert_eq!(
            problem(&format!("LUT_3D_SIZE 2\n{row}{bad}\n")),
            at_line(3, CubeLineProblem::Numbers(3)),
            "{bad:?}"
        );
    }
    assert_eq!(
        problem("LUT_3D_SIZE 2\nLUT_IN_VIDEO_RANGE\n"),
        at_line(2, CubeLineProblem::Unknown("LUT_IN_VIDEO_RANGE".into()))
    );
    assert_eq!(
        problem(&format!("LUT_3D_SIZE 2\n{row}DOMAIN_MAX 2 2 2\n")),
        at_line(3, CubeLineProblem::AfterTable)
    );
    for domain in [
        "DOMAIN_MIN 1 0 0",
        "DOMAIN_MAX 1 1 0",
        "LUT_3D_INPUT_RANGE 1 0",
    ] {
        assert_eq!(
            problem(&format!("{domain}\n{}", cube("", 2, swap))),
            CubeError::Domain,
            "{domain:?}"
        );
    }
}

/// A binary file named `.cube`: what is told of it fits on a line.
#[test]
fn an_unknown_keyword_is_told_shortly() {
    let mut bytes = vec![b'A'; 5000];
    bytes.extend([0xff, 0x1b, b'\n']);
    let told = CubeLut::parse(&bytes).unwrap_err().to_string();
    assert!(told.len() < 100, "{told}");
    assert!(told.is_ascii() && !told.contains('\x1b'), "{told:?}");
}

/// The nodes a file has are those the GPU gets, not ones between them.
#[test]
fn a_table_the_gpu_can_hold_is_baked_as_it_is() {
    let bent = |rgb: [f64; 3]| rgb.map(|v| v.powf(1.3));
    for size in [3, 17, 32, 65] {
        let lut = alone(read(&cube("", size, bent))).bake().unwrap().unwrap();
        assert_eq!(lut.size(), size);
        let written = lut.nodes().nth(1).unwrap()[0];
        let expected = (1.0 / (size - 1) as f64).powf(1.3) * 65535.0;
        assert!((f64::from(written) - expected).abs() <= 0.6, "{size}");
    }
}

#[test]
fn another_table_is_sampled_with_as_many_nodes_as_the_gpu_can_hold() {
    let large = alone(read(&cube("", 80, swap))).bake().unwrap().unwrap();
    let ranged = "DOMAIN_MIN 0 0 0\nDOMAIN_MAX 2 2 2\n";
    let ranged = alone(read(&cube(ranged, 3, swap))).bake().unwrap().unwrap();
    assert_eq!((large.size(), ranged.size()), (65, 65));
    let rgb = [0.2, 0.4, 0.9];
    assert!(near(large.apply(rgb), swap(rgb), 1e-4));
    assert!(near(ranged.apply(rgb), swap(rgb).map(|v| v / 2.0), 1e-4));
}

#[test]
fn a_table_that_changes_nothing_is_no_correction() {
    for size in [2, 33, 65, 70] {
        let correction = alone(read(&cube("", size, |rgb| rgb)));
        assert_eq!(correction.bake(), Ok(None), "{size}");
    }
}

/// Colors past the ends of the signal are cut there.
#[test]
fn values_past_the_signal_are_clamped() {
    let lut = read(&cube("", 3, |rgb| rgb.map(|v| v * 4.0 - 1.0)));
    let lut = alone(lut).bake().unwrap().unwrap();
    assert_eq!(lut.apply([0.0, 0.5, 1.0]), [0.0, 1.0, 1.0]);
}

/// Between two nodes, what is past the ends does not count (Codex C2): not in the file's own
/// table, and not in one it is sampled to, whose nodes are where the file has none.
#[test]
fn values_past_the_signal_do_not_bend_what_is_between_the_nodes() {
    let ranged = "DOMAIN_MAX 1.5 1.5 1.5\n";
    let look = read(&cube(ranged, 2, |rgb| rgb.map(|v| v * 2.0 - 1.0)));
    let gray = [0.75; 3];
    assert!(near(look.apply(gray), [0.5; 3], 1e-9), "{look:?}");
    let lut = alone(look).bake().unwrap().unwrap();
    assert_eq!(lut.size(), 65, "sampled");
    let made = lut.apply(gray);
    assert!(near(made, [0.5; 3], 1.0 / 65535.0), "{made:?}");
}

#[test]
fn a_table_that_leaves_nothing_to_read_is_refused() {
    let gray = alone(read(&cube("", 2, |_| [0.5; 3])));
    assert_eq!(gray.bake(), Err(BakeError::Unreadable));
    let negative = alone(read(&cube("", 2, |rgb| rgb.map(|v| 1.0 - v))));
    assert!(negative.bake().is_ok(), "a negative can be read");
}

/// The look is of the picture, so the profile takes what it made to the monitor.
#[test]
fn the_look_comes_before_the_profile() {
    let profile = IccProfile::parse(include_bytes!("profiles/matrix-gamma-vcgt.icc")).unwrap();
    let both = Correction {
        look: Some(read(&cube("", 17, swap))),
        profile: Some(profile.clone()),
    };
    let lut = both.bake().unwrap().unwrap();
    for rgb in [[0.5, 0.25, 0.75], [1.0, 0.5, 0.0], [0.0; 3], [1.0; 3]] {
        let (made, expected) = (lut.apply(rgb), profile.device_codes(swap(rgb)));
        assert!(
            near(made, expected, 1.5 / 255.0),
            "{rgb:?}: {made:?}, not {expected:?}"
        );
    }
}

proptest! {
    #[test]
    fn no_bytes_panic(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
        let _ = CubeLut::parse(&bytes);
    }

    #[test]
    fn no_line_panics(lines in proptest::collection::vec(
        prop_oneof![
            "(LUT_3D_SIZE|LUT_1D_SIZE|DOMAIN_MIN|DOMAIN_MAX|LUT_3D_INPUT_RANGE|TITLE)[ -9]{0,12}",
            "[-+.e0-9 ]{0,16}",
            Just("0 1 0.5".to_owned()),
        ],
        0..24,
    )) {
        if let Ok(lut) = CubeLut::parse(lines.join("\n").as_bytes()) {
            let made = lut.apply([0.3, f64::NAN, 7.0]);
            prop_assert!(made.iter().all(|v| v.is_finite()));
        }
    }
}
