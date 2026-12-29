// SPDX-License-Identifier: GPL-3.0-or-later
//! The profiles of made-up monitors against LittleCMS (`profiles.py` made both the profiles
//! and the values, and says how).

use koke_correction::{Correction, IccProfile};

const EXPECTED: &str = include_str!("profiles/expected.txt");

const PROFILES: [(&str, &[u8]); 9] = [
    ("matrix-para", include_bytes!("profiles/matrix-para.icc")),
    ("matrix-leak", include_bytes!("profiles/matrix-leak.icc")),
    (
        "matrix-gamma-vcgt",
        include_bytes!("profiles/matrix-gamma-vcgt.icc"),
    ),
    ("matrix-curv", include_bytes!("profiles/matrix-curv.icc")),
    ("lut-mft2-lab", include_bytes!("profiles/lut-mft2-lab.icc")),
    ("lut-mft2-xyz", include_bytes!("profiles/lut-mft2-xyz.icc")),
    ("lut-mft1-lab", include_bytes!("profiles/lut-mft1-lab.icc")),
    ("lut-mba-lab", include_bytes!("profiles/lut-mba-lab.icc")),
    ("lut-mba-xyz", include_bytes!("profiles/lut-mba-xyz.icc")),
];

/// How many colors the whole range is looked at with.
const COLORS: u32 = 5000;

/// The compositor's codes and the device's, in [0, 1], of the profile `name`.
fn expected(name: &str) -> Vec<([f64; 3], [f64; 3])> {
    let section = EXPECTED
        .split('[')
        .find_map(|s| s.strip_prefix(name)?.strip_prefix("]\n"));
    let rows = section
        .expect("the profile has values")
        .lines()
        .map(|line| {
            let codes: Vec<f64> = line
                .split(' ')
                .map(|v| v.parse::<f64>().unwrap() / 255.0)
                .collect();
            (
                [codes[0], codes[1], codes[2]],
                [codes[3], codes[4], codes[5]],
            )
        });
    rows.collect()
}

/// The mean and the greatest difference, in 8-bit codes, of `f` from what is expected.
fn difference(name: &str, f: impl Fn([f64; 3]) -> [f64; 3]) -> (f64, f64) {
    let rows = expected(name);
    let differences: Vec<f64> = (rows.iter())
        .flat_map(|(from, to)| {
            let codes = f(*from);
            (0..3).map(move |c| (codes[c] - to[c]).abs() * 255.0)
        })
        .collect();
    let sum: f64 = differences.iter().sum();
    (
        sum / differences.len() as f64,
        differences.into_iter().fold(0.0, f64::max),
    )
}

#[test]
fn the_profiles_give_what_littlecms_gives() {
    let mut far = Vec::new();
    for (name, bytes) in PROFILES {
        let profile = IccProfile::parse(bytes).unwrap();
        let (mean, most) = difference(name, |rgb| profile.device_codes(rgb));
        println!("{name}: mean {mean:.4}, most {most:.4} of 255");
        far.extend((most > 0.03).then_some(name));
    }
    assert_eq!(far, [""; 0]);
}

/// What the LUT adds to that: it holds the profile at its nodes alone.
#[test]
fn the_luts_keep_close_to_the_profiles() {
    let mut far = Vec::new();
    for (name, bytes) in PROFILES {
        let correction = Correction {
            profile: Some(IccProfile::parse(bytes).unwrap()),
            ..Correction::default()
        };
        let lut = correction.bake().unwrap().expect("it corrects");
        assert_eq!(lut.size(), 65);
        let (mean, most) = difference(name, |rgb| lut.apply(rgb));
        println!("{name}: mean {mean:.4}, most {most:.4} of 255");
        far.extend((mean > 0.05 || most > 1.0).then_some(name));
    }
    assert_eq!(far, [""; 0]);
}

/// The same over the whole range of colors, those where a channel leaves the monitor's gamut
/// among them: a corner that no grid can hold.
#[test]
fn the_luts_are_near_the_profiles_everywhere() {
    // Kronecker's sequence of the plastic number's kin: it fills the cube evenly.
    let steps = [
        0.819_172_513_396_164_4,
        0.671_043_606_703_789_2,
        0.549_700_477_901_970_4,
    ];
    let colors = |i: u32| steps.map(|step: f64| (0.5 + step * f64::from(i)).fract());
    let mut far = Vec::new();
    for (name, bytes) in PROFILES {
        let profile = IccProfile::parse(bytes).unwrap();
        let correction = Correction {
            profile: Some(profile.clone()),
            ..Correction::default()
        };
        let lut = correction.bake().unwrap().expect("it corrects");
        let (mut sum, mut most) = (0.0, 0.0_f64);
        for rgb in (0..COLORS).map(colors) {
            let (made, exact) = (lut.apply(rgb), profile.device_codes(rgb));
            for c in 0..3 {
                let difference = (made[c] - exact[c]).abs() * 255.0;
                sum += difference;
                most = most.max(difference);
            }
        }
        let mean = sum / f64::from(3 * COLORS);
        println!("{name}: mean {mean:.4}, most {most:.4} of 255");
        far.extend((mean > 0.1 || most > 10.0).then_some(name));
    }
    assert_eq!(far, [""; 0]);
}
