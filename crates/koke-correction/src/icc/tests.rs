// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::LazyLock;

use proptest::prelude::*;

use super::*;
use crate::{BakeError, Correction};

/// A profile's file of the given tags, relative to XYZ.
#[derive(Clone)]
struct Sketch {
    version: u8,
    class: [u8; 4],
    device: [u8; 4],
    pcs: [u8; 4],
    tags: Vec<([u8; 4], Vec<u8>)>,
}

impl Sketch {
    fn bytes(&self) -> Vec<u8> {
        let mut table = u32::try_from(self.tags.len())
            .unwrap()
            .to_be_bytes()
            .to_vec();
        let mut data = Vec::new();
        for (name, tag) in &self.tags {
            let start = 132 + 12 * self.tags.len() + data.len();
            table.extend_from_slice(name);
            table.extend(u32::try_from(start).unwrap().to_be_bytes());
            table.extend(u32::try_from(tag.len()).unwrap().to_be_bytes());
            data.extend_from_slice(tag);
            data.resize(data.len().next_multiple_of(4), 0);
        }
        let mut bytes = vec![0; 128];
        bytes.extend(table);
        bytes.extend(data);
        let size = u32::try_from(bytes.len()).unwrap();
        bytes[..4].copy_from_slice(&size.to_be_bytes());
        bytes[8] = self.version;
        bytes[12..16].copy_from_slice(&self.class);
        bytes[16..20].copy_from_slice(&self.device);
        bytes[20..24].copy_from_slice(&self.pcs);
        bytes[36..40].copy_from_slice(b"acsp");
        bytes
    }

    fn parse(&self) -> Result<IccProfile, IccError> {
        IccProfile::parse(&self.bytes())
    }

    fn with(mut self, name: &[u8; 4], tag: Vec<u8>) -> Self {
        self.tags.retain(|(other, _)| other != name);
        self.tags.push((*name, tag));
        self
    }

    fn without(mut self, name: &[u8; 4]) -> Self {
        self.tags.retain(|(other, _)| other != name);
        self
    }
}

fn s15(v: f64) -> [u8; 4] {
    #[expect(clippy::cast_possible_truncation, reason = "the tests' small numbers")]
    ((v * 65536.0).round() as i32).to_be_bytes()
}

fn tag(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    [&kind[..], &[0; 4]]
        .into_iter()
        .chain(parts.iter().copied())
        .flatten()
        .copied()
        .collect()
}

fn numbers(values: &[f64]) -> Vec<u8> {
    values.iter().flat_map(|&v| s15(v)).collect()
}

fn para(form: u8, params: &[f64]) -> Vec<u8> {
    tag(b"para", &[&[0, form, 0, 0], &numbers(params)])
}

fn curv(samples: &[u16]) -> Vec<u8> {
    let count = u32::try_from(samples.len()).unwrap().to_be_bytes();
    let samples: Vec<u8> = samples.iter().flat_map(|v| v.to_be_bytes()).collect();
    tag(b"curv", &[&count, &samples])
}

/// An `mAB ` or `mBA ` of XYZ of a matrix's offsets alone, between curves that change nothing,
/// and the `B` curves of the gammas `b`.
fn stages(kind: &[u8; 4], b: [f64; 3], offsets: [f64; 3]) -> Vec<u8> {
    let curves = |gammas: [f64; 3]| gammas.map(|g| para(0, &[g])).concat();
    let (b, m) = (curves(b), curves([1.0; 3]));
    let matrix = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let matrix = [numbers(&matrix), numbers(&offsets)].concat();
    let at = |before: usize| u32::try_from(32 + before).unwrap().to_be_bytes();
    let (matrix_at, m_at) = (at(b.len()), at(b.len() + matrix.len()));
    let head = [[3, 3, 0, 0], at(0), matrix_at, m_at, [0; 4], [0; 4]].concat();
    tag(kind, &[&head, &b, &matrix, &m])
}

/// The monitor that kokeWM's SDR signal is made for: BT.709 with gamma 2.2.
fn own() -> Sketch {
    let to_pcs = rgb_to_pcs(&Primaries::BT709).unwrap().0;
    let column = |c: usize| tag(b"XYZ ", &[&numbers(&to_pcs.map(|row| row[c]))]);
    let mut sketch = Sketch {
        version: 4,
        class: *b"mntr",
        device: *b"RGB ",
        pcs: *b"XYZ ",
        tags: vec![
            (*b"rXYZ", column(0)),
            (*b"gXYZ", column(1)),
            (*b"bXYZ", column(2)),
        ],
    };
    for name in [b"rTRC", b"gTRC", b"bTRC"] {
        sketch = sketch.with(name, para(0, &[2.2]));
    }
    sketch
}

/// What the profiles' numbers of 16 binary places come to in code values: most, near black.
const ROUNDING: f64 = 6e-3;

fn assert_codes(profile: &IccProfile, rgb: [f64; 3], expected: [f64; 3], within: f64) {
    let codes = profile.device_codes(rgb);
    let near = codes
        .iter()
        .zip(expected)
        .all(|(a, b)| (a - b).abs() <= within);
    assert!(near, "{rgb:?} became {codes:?}, not {expected:?}");
}

#[test]
fn a_monitor_like_the_signal_is_sent_it_as_it_is() {
    let profile = own().parse().unwrap();
    for rgb in [
        [0.0; 3],
        [1.0; 3],
        [0.5; 3],
        [0.02, 0.4, 0.9],
        [1.0, 0.0, 0.0],
    ] {
        assert_codes(&profile, rgb, rgb, ROUNDING);
    }
    // Out of the signal's range.
    assert_codes(&profile, [-1.0, 2.0, f64::NAN], [0.0, 1.0, 0.0], ROUNDING);
}

/// What `vcgt` made of the monitor before it was measured is made of the codes last.
#[test]
fn the_calibration_comes_last() {
    let head = |kind: u32| kind.to_be_bytes();
    let shape = |channels: u8, count: u8, width: u8| [0, channels, 0, count, 0, width];
    let half = [0, 0, 0x40, 0, 0x80, 0].as_slice();
    let one = tag(b"vcgt", &[&head(0), &shape(1, 3, 2), half]);
    let profile = own().with(b"vcgt", one).parse().unwrap();
    assert_codes(&profile, [1.0, 0.5, 0.0], [0.5, 0.25, 0.0], ROUNDING);

    let bytes = tag(
        b"vcgt",
        &[&head(0), &shape(3, 2, 1), &[0, 255, 0, 51, 51, 255]],
    );
    let profile = own().with(b"vcgt", bytes).parse().unwrap();
    assert_codes(&profile, [1.0; 3], [1.0, 0.2, 1.0], ROUNDING);
    assert_codes(&profile, [0.0; 3], [0.0, 0.0, 0.2], ROUNDING);

    let formula = numbers(&[1.0, 0.0, 0.8, 2.0, 0.0, 1.0, 1.0, 0.1, 1.0]);
    let profile = own()
        .with(b"vcgt", tag(b"vcgt", &[&head(1), &formula]))
        .parse()
        .unwrap();
    assert_codes(&profile, [0.5; 3], [0.4, 0.25, 0.55], ROUNDING);
}

/// A measured curve may be flat, or dip, near black: the least code that is light enough is
/// taken.
#[test]
fn a_curve_that_does_not_always_rise_is_inverted() {
    let mut sketch = own();
    for name in [b"rTRC", b"gTRC", b"bTRC"] {
        sketch = sketch.with(name, curv(&[0, 0, 0x4000, 0x3000, 0xffff]));
    }
    let profile = sketch.parse().unwrap();
    assert_codes(&profile, [0.0; 3], [0.0; 3], 1e-9);
    let light = 0.25_f64.powf(1.0 / 2.2);
    assert_codes(&profile, [light; 3], [0.5; 3], 1e-3);
}

/// Tables of the relative intent come before those of the perceptual one, and both before the
/// matrix.
#[test]
fn the_relative_table_is_taken_first() {
    let white = PCS_WHITE.map(|v| v * 32768.0 / 65535.0);
    let both = own()
        .with(b"B2A0", stages(b"mBA ", [1.0; 3], [0.0; 3]))
        .with(b"B2A1", stages(b"mBA ", [2.0, 3.0, 1.5], [0.0; 3]));
    let relative = [white[0].powi(2), white[1].powi(3), white[2].powf(1.5)];
    let white_of = |sketch: &Sketch, codes| {
        assert_codes(&sketch.parse().unwrap(), [1.0; 3], codes, 1e-4);
    };
    white_of(&both, relative);
    white_of(&both.without(b"B2A1"), white);
}

/// The black of the way back is where the signal's goes: not without that way, and not to one
/// that is no black.
#[test]
fn a_tables_black_is_that_of_its_way_back() {
    let table = own().with(b"B2A1", stages(b"mBA ", [1.0; 3], [0.0; 3]));
    let encoded = |y: f64| PCS_WHITE.map(|v| v * y * 32768.0 / 65535.0);
    let leaks = |y: f64| {
        let back = stages(b"mAB ", [1.0; 3], encoded(y));
        table.clone().with(b"A2B1", back).parse().unwrap()
    };
    assert_codes(&table.parse().unwrap(), [0.0; 3], [0.0; 3], 1e-9);
    assert_codes(&leaks(0.01), [0.0; 3], encoded(0.01), 1e-4);
    assert_codes(&leaks(0.01), [1.0; 3], encoded(1.0), 1e-4);
    // An L* of 49 and one of 51.
    assert_codes(&leaks(0.176), [0.0; 3], encoded(0.176), 1e-4);
    assert_codes(&leaks(0.192), [0.0; 3], [0.0; 3], 1e-9);
}

/// `(a·x + b)^g` from where it is above 0.
#[test]
fn a_curve_that_starts_late_is_inverted() {
    let mut sketch = own();
    for name in [b"rTRC", b"gTRC", b"bTRC"] {
        sketch = sketch.with(name, para(1, &[2.2, 1.25, -0.25]));
    }
    let profile = sketch.parse().unwrap();
    for gray in [0.1, 0.5, 1.0] {
        let code = (gray + 0.25) / 1.25;
        assert_codes(&profile, [gray; 3], [code; 3], ROUNDING);
    }
}

/// Adobe Gamma called its 16-bit tables 8-bit ones, in a tag of this one length.
#[test]
fn the_calibration_of_adobe_gamma_is_read_as_it_was_meant() {
    let ramp: Vec<u8> = (0..256_u16).flat_map(|v| (v * 128).to_be_bytes()).collect();
    let head = [0, 0, 0, 0, 0, 3, 1, 0, 0, 1];
    let mut table = tag(b"vcgt", &[&head, &ramp, &ramp, &ramp]);
    table.resize(1584, 0);
    let profile = own().with(b"vcgt", table).parse().unwrap();
    let half = 255.0 * 128.0 / 65535.0;
    assert_codes(&profile, [1.0, 0.5, 0.0], [half, half / 2.0, 0.0], ROUNDING);
}

/// The black that a monitor cannot go below is where the signal's black goes, and the
/// signal's dark grays stay apart.
#[test]
fn a_leaking_black_does_not_swallow_the_dark_grays() {
    let leak: f64 = 0.02;
    let mut sketch = own();
    for name in [b"rTRC", b"gTRC", b"bTRC"] {
        // (1 - leak) x^2.2 + leak
        let a = (1.0 - leak).powf(1.0 / 2.2);
        sketch = sketch.with(name, para(2, &[2.2, a, 0.0, leak]));
    }
    let profile = sketch.parse().unwrap();
    for gray in [0.0, 0.01, 0.05, 0.1, 0.5, 1.0] {
        assert_codes(&profile, [gray; 3], [gray; 3], 3e-3);
    }
}

#[test]
fn a_file_that_is_no_monitors_profile_is_refused_with_the_reason() {
    let refused = |sketch: Sketch| sketch.parse().unwrap_err().to_string();
    assert_eq!(IccProfile::parse(b"").unwrap_err(), IccError::NotAProfile);
    assert_eq!(
        IccProfile::parse(&[0; 500]).unwrap_err(),
        IccError::NotAProfile
    );
    assert_eq!(
        refused(Sketch {
            version: 5,
            ..own()
        }),
        "it is of ICC version 5; versions 2 to 4 are read"
    );
    assert_eq!(
        refused(Sketch {
            class: *b"prtr",
            ..own()
        }),
        "it is a profile of the class prtr, not a monitor's (mntr)"
    );
    assert_eq!(
        refused(Sketch {
            device: *b"CMYK",
            ..own()
        }),
        "its device's colors are CMYK, not RGB"
    );
    assert_eq!(
        refused(Sketch {
            pcs: *b"Luv ",
            ..own()
        }),
        "its connection space is Luv, not XYZ or Lab"
    );
    let bytes = own().bytes();
    assert_eq!(
        IccProfile::parse(&bytes[..300]).unwrap_err().to_string(),
        format!(
            "it is cut short: 300 of its {} bytes are there",
            bytes.len()
        )
    );
}

/// The size in the header is where the profile ends: what a file has past it is not read
/// (Codex C4).
#[test]
fn what_is_past_the_declared_size_is_no_part_of_the_profile() {
    let own = own().bytes();
    let declaring = |size: usize| {
        let mut bytes = own.clone();
        bytes[..4].copy_from_slice(&u32::try_from(size).unwrap().to_be_bytes());
        IccProfile::parse(&bytes)
    };
    let table_end = 132 + 12 * 6;
    for size in [0, 127, 131, 132, table_end - 1] {
        assert_eq!(
            declaring(size).unwrap_err().to_string(),
            format!("its header says that it ends after {size} bytes, before its tags' table does")
        );
    }
    for size in [table_end, own.len() - 4] {
        let reason = declaring(size).unwrap_err().to_string();
        assert!(
            reason.ends_with("tag ends before its data does"),
            "{reason}"
        );
    }
    let mut followed = own.clone();
    followed.extend([0xff; 64]);
    assert!(IccProfile::parse(&followed).is_ok());
}

/// The chains that a table of version 4 may be (ICC.1:2022, 10.12 and 10.13): one without its
/// `B` curves, or with half of another part, is no way to the monitor (Codex C4).
#[test]
fn a_table_of_missing_parts_is_refused() {
    // The curves, the matrix and the color table that change nothing.
    let curves = para(0, &[1.0]).repeat(3);
    let matrix = numbers(&[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
    let mut table = [[2; 3].as_slice(), &[0; 13], &[1, 0, 0, 0]].concat();
    for node in 0..8 {
        table.extend([4, 2, 1].map(|bit| if node & bit == 0 { 0 } else { 255 }));
    }
    let of = |kind: &[u8; 4], there: [bool; 5]| {
        let (mut offsets, mut data) = (Vec::new(), Vec::new());
        for (there, part) in there
            .into_iter()
            .zip([&curves, &matrix, &curves, &table, &curves])
        {
            let at = if there { 32 + data.len() } else { 0 };
            offsets.extend(u32::try_from(at).unwrap().to_be_bytes());
            if there {
                data.extend_from_slice(part);
            }
        }
        tag(kind, &[&[3, 3, 0, 0], &offsets, &data])
    };
    for parts in 0..32_u8 {
        let there @ [b, matrix, m, table, a] = [1, 2, 4, 8, 16].map(|bit| parts & bit != 0);
        let allowed = b && matrix == m && table == a;
        let ways = [
            own().with(b"B2A1", of(b"mBA ", there)),
            (own().with(b"B2A1", of(b"mBA ", [true; 5]))).with(b"A2B1", of(b"mAB ", there)),
        ];
        for (sketch, name) in ways.into_iter().zip(["B2A1", "A2B1"]) {
            let refused = sketch.parse().err().map(|error| error.to_string());
            let reason = format!("its {name} tag cannot be used: it lacks some of its parts");
            assert_eq!(refused, (!allowed).then_some(reason), "{there:?}");
        }
    }
}

/// A curve of two parts must not fall where they meet either: its inverse would leap over the
/// codes between (Codex C5).
#[test]
fn a_curve_that_falls_at_its_break_is_refused() {
    let with = |curve: Vec<u8>| {
        let sketch = [b"rTRC", b"gTRC", b"bTRC"]
            .iter()
            .fold(own(), |sketch, name| sketch.with(name, curve.clone()));
        sketch.parse()
    };
    for (why, falling) in [
        ("to 0", para(3, &[1.0, 1.0, -0.5, 1.0, 0.5])),
        ("a little", para(3, &[1.0, 1.0, 0.0, 1.002, 0.5])),
        ("at white", para(3, &[1.0, 0.75, 0.0, 1.0, 1.0])),
        (
            "with offsets",
            para(4, &[1.0, 1.0, 0.0, 1.0, 0.5, 0.1, 0.2]),
        ),
        ("after it", para(3, &[2.0, 1.0, -0.5, 0.45, 0.2])),
    ] {
        assert_eq!(
            with(falling).unwrap_err().to_string(),
            "its rTRC tag cannot be used: the tone curve does not rise",
            "{why}"
        );
    }
    // Those of sRGB, of BT.709 (whose own numbers fall by 6e-5) and of L*, one with offsets,
    // one that leaps up, and one whose break is past white.
    for (what, rising) in [
        (
            "sRGB",
            para(3, &[2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045]),
        ),
        (
            "BT.709",
            para(
                3,
                &[1.0 / 0.45, 1.0 / 1.099, 0.099 / 1.099, 1.0 / 4.5, 0.081],
            ),
        ),
        (
            "L*",
            para(3, &[3.0, 1.0 / 1.16, 0.16 / 1.16, 27.0 / 243.89, 0.08]),
        ),
        ("offsets", para(4, &[1.0, 0.5, 0.0, 1.0, 0.5, 0.35, 0.1])),
        ("leaps up", para(3, &[1.0, 1.0, 0.0, 0.5, 0.5])),
        ("past white", para(3, &[1.0, 1.0, -1.5, 1.0, 1.5])),
    ] {
        let profile = with(rising).unwrap_or_else(|error| panic!("{what}: {error}"));
        let mut last = 0.0;
        for step in 0..=1000 {
            let [code, ..] = profile.device_codes([f64::from(step) / 1000.0; 3]);
            assert!(code >= last, "{what}: {code} after {last}");
            last = code;
        }
    }
}

#[test]
fn a_tag_that_cannot_be_used_is_named() {
    let refused = |sketch: Sketch| sketch.parse().unwrap_err().to_string();
    assert_eq!(
        refused(own().without(b"gTRC")),
        "it has no way from colors to the monitor's: neither B2A0 nor a matrix with curves"
    );
    assert_eq!(
        refused(own().with(b"gTRC", tag(b"text", &[]))),
        "its gTRC tag is of the type text, which is not read there"
    );
    assert_eq!(
        refused(own().with(b"rTRC", curv(&[1, 2])[..14].to_vec())),
        "its rTRC tag ends before its data does"
    );
    let samples = u32::MAX.to_be_bytes();
    assert_eq!(
        refused(own().with(b"rTRC", tag(b"curv", &[&samples]))),
        "its rTRC tag ends before its data does"
    );
    for flat in [
        curv(&[9; 4]),
        curv(&[9, 8]),
        curv(&[0]),
        para(0, &[0.0]),
        para(3, &[2.0, 0.0, 1.0, 0.0, 0.0]),
    ] {
        let reason = refused(own().with(b"bTRC", flat));
        assert!(
            reason.starts_with("its bTRC tag cannot be used: "),
            "{reason}"
        );
    }
    let red = own().tags[0].1.clone();
    assert_eq!(
        refused(own().with(b"gXYZ", red)),
        "its rXYZ tag cannot be used: the primaries span no space"
    );
    // A table that is there and broken is not passed over for the matrix.
    assert_eq!(
        refused(own().with(b"B2A0", tag(b"mft2", &[&[3, 4, 9, 0]]))),
        "its B2A0 tag cannot be used: it does not take 3 channels to 3"
    );
}

/// The profile can be read, but nobody could read the screen to take it out again.
#[test]
fn a_profile_that_would_black_the_output_out_is_refused() {
    let nothing = numbers(&[1.0, 0.0, 0.1, 1.0, 0.0, 0.1, 1.0, 0.0, 0.1]);
    let dark = own().with(b"vcgt", tag(b"vcgt", &[&1_u32.to_be_bytes(), &nothing]));
    let correction = Correction {
        profile: Some(dark.parse().unwrap()),
        ..Correction::default()
    };
    assert_eq!(correction.bake().unwrap_err(), BakeError::Unreadable);
}

#[test]
fn an_output_without_a_profile_is_not_corrected() {
    assert_eq!(Correction::default().bake().unwrap(), None);
}

/// A profile of every kind of table and its files, to break.
static WHOLE: LazyLock<Vec<Vec<u8>>> = LazyLock::new(|| {
    vec![
        own().bytes(),
        include_bytes!("../../tests/profiles/matrix-gamma-vcgt.icc").to_vec(),
        include_bytes!("../../tests/profiles/lut-mba-xyz.icc").to_vec(),
        include_bytes!("../../tests/profiles/lut-mft1-lab.icc").to_vec(),
        include_bytes!("../../tests/profiles/lut-mft2-lab.icc").to_vec(),
        include_bytes!("../../tests/profiles/lut-mba-lab.icc").to_vec(),
    ]
});

proptest! {
    /// Whatever became of a file: it is refused, or gives code values.
    #[test]
    fn a_broken_file_does_not_panic(
        which in 0..6_usize,
        breaks in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>(), any::<bool>()), 1..6),
        cut in prop::option::weighted(0.2, any::<prop::sample::Index>()),
    ) {
        let mut bytes = WHOLE[which].clone();
        for (at, value, early) in breaks {
            // Most of what decides how the file is read is at its start.
            let within = if early { 400.min(bytes.len()) } else { bytes.len() };
            bytes[at.index(within)] = value;
        }
        if let Some(cut) = cut {
            bytes.truncate(cut.index(bytes.len()));
        }
        if let Ok(profile) = IccProfile::parse(&bytes) {
            for rgb in [[0.0; 3], [1.0; 3], [0.2, 0.7, 0.4], [0.999, 0.0, 0.01]] {
                let codes = profile.device_codes(rgb);
                prop_assert!(codes.iter().all(|v| (0.0..=1.0).contains(v)), "{codes:?}");
            }
        }
    }
}
