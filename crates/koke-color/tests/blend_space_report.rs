// SPDX-License-Identifier: GPL-3.0-or-later
//! M1b C2 (m1b-plan 2.2): the offline blend-space comparison. kokeWM's `RefWhiteExtended`,
//! KWin's `PeakRelative` and `LinearLight` are measured on G-B1 (SDR consistency), G-B2 (FP16
//! precision) and G-B3 (translucency over highlights). G-B2 measures the FP16 scene a model
//! holds its composites in; linear blending gives the same light in any primaries, so
//! `LinearLight` is measured in a BT.709 and in a BT.2020 scene. `blend_space_report` writes
//! the tables to `target/m1b-c2/`: a deterministic record and a regression guard.
//!
//! The rule frozen in P0 (chapter 12, decision 4) failed for kokeWM's model (G-B2 on BT.2020
//! primaries, both parts of G-B3), and no candidate passed it, the variants below included:
//! G-B3's angle criterion fails every one of them, so it does not discriminate. On
//! 2026-10-02 the user decided to keep ADR-004 (BT.709, signed gamma 2.2, 1.0 = reference
//! white, extended range); kokeWM's specific weakness, the hue of translucent overlays over
//! BT.2020-saturated HDR highlights not being monotone in α, is revisited in M5. So the
//! report still judges every candidate by the rule, but the test no longer asserts it. It
//! asserts what must not get worse for kokeWM's model: G-B1 within 1e-9 ΔE_ITP, G-B2's worst
//! stimulus within 0.2 ΔE_ITP with every neutral (at least one) within the code limits, and
//! at most the 8 non-monotone G-B3 sequences measured then. G-B3's angles and the rest are
//! recorded.
//!
//! After the stop at C2, the user asked for variants measured the same way, as extra rows (not
//! models of the plan; G-B3's best model stays the best of the plan's three): V1 is kokeWM's
//! model in BT.2020 ([`Bt2020BlendSpace`]), V2 is the existing `LinearLight, BT.2020 FP16`
//! row, and V3 blends like V1 but holds kokeWM's BT.709 scene. The variant section also
//! compares the SDR output with M1a's and holds BT.709 content in each scene for the SDR
//! output (G-B2's mirror; recorded, not a gate).

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use koke_color::blend_models::{LinearLight, PeakRelative, RefWhiteExtended};
use koke_color::metrics::{Ictcp, delta_e_itp, hue_shift};
use koke_color::{
    BlendModel, BlendSpace, DisplayLuminance, Mat3, Nits, OutputColor, Primaries, TransferFunction,
    rgb_to_rgb, sanitize,
};

/// G-B1: kokeWM's SDR consistency is structural; only numerical error is allowed (ΔE_ITP).
const G_B1_MAX_DELTA_E: f64 = 1e-9;
/// G-B2: FP16's error in 10-bit PQ codes before quantization...
const G_B2_MAX_CODES: f64 = 0.5;
/// ...and after it.
const G_B2_MAX_QUANTIZED_CODES: f64 = 1.0;
/// G-B3: kokeWM's hue change passes if it is at most this many degrees...
const G_B3_MAX_DEGREES: f64 = 2.0;
/// ...or at most this many degrees more than the best model's.
const G_B3_MAX_DEGREES_FROM_BEST: f64 = 0.5;
/// How far a hue sequence may step back and still count as monotone in α: rounding only.
const MONOTONE_TOL_DEGREES: f64 = 1e-9;

/// The regression guard on kokeWM's model (the user's decision, 2026-10-02). G-B1 keeps its
/// own limit ([`G_B1_MAX_DELTA_E`]). G-B2: the largest ΔE_ITP FP16 may cause in any stimulus
/// (0.1785 when the decision was made).
const GUARD_G_B2_MAX_DELTA_E: f64 = 0.2;
/// G-B3: the most overlay sequences whose hue change may be non-monotone in α (the count when
/// the decision was made).
const GUARD_G_B3_MAX_NON_MONOTONE: usize = 8;

/// The default reference white (m1b-plan 3). The SDR output's white is the same, so both
/// outputs show SDR content at the same absolute luminance.
const REFERENCE_WHITE: f64 = 203.0;
/// DP-2's EDID (m1b-plan 1.2): KWin's 1.0 on the HDR output.
const PEAK: f64 = 1107.1;
const MAX_FRAME_AVERAGE: f64 = 972.2;
const MIN_LUMINANCE: f64 = 0.1064;
/// KWin tone maps a surface whose source declares more than this times the display's peak
/// (colormanagement.glsl, `doTonemapping`); `PeakRelative` does not.
const KWIN_TONE_MAP_ABOVE: f64 = 1.01;
/// The largest 10-bit code.
const CODE_MAX: f64 = 1023.0;
/// The largest 8-bit code: the SDR output's.
const SDR_CODE_MAX: f64 = 255.0;
/// The coverages of the translucent content.
const ALPHAS: [f64; 3] = [0.25, 0.5, 0.75];

/// SDR content (BT.709 gamma 2.2 code values): what translucent UI is made of.
const SDR_COLORS: [(&str, [f64; 3]); 13] = [
    ("black", [0.0; 3]),
    ("white", [1.0; 3]),
    ("gray 50 %", [0.5; 3]),
    ("dark gray #303030", [48.0 / 255.0; 3]),
    (
        "light gray #f6f5f4",
        [246.0 / 255.0, 245.0 / 255.0, 244.0 / 255.0],
    ),
    ("red", [1.0, 0.0, 0.0]),
    ("green", [0.0, 1.0, 0.0]),
    ("blue", [0.0, 0.0, 1.0]),
    ("cyan", [0.0, 1.0, 1.0]),
    ("magenta", [1.0, 0.0, 1.0]),
    ("yellow", [1.0, 1.0, 0.0]),
    (
        "accent blue #3584e4",
        [53.0 / 255.0, 132.0 / 255.0, 228.0 / 255.0],
    ),
    ("orange #ff7800", [1.0, 120.0 / 255.0, 0.0]),
];

/// G-B2's colors, as linear BT.2020 per cd/m² of signal.
const PRECISION_COLORS: [(&str, [f64; 3]); 4] = [
    ("neutral", [1.0; 3]),
    ("BT.2020 red", [1.0, 0.0, 0.0]),
    ("BT.2020 green", [0.0, 1.0, 0.0]),
    ("BT.2020 blue", [0.0, 0.0, 1.0]),
];

/// G-B3's highlights (linear BT.2020 per cd/m² of signal) and their signal levels.
const HIGHLIGHTS: [(&str, [f64; 3]); 2] = [
    ("BT.2020 red", [1.0, 0.0, 0.0]),
    ("BT.2020 green", [0.0, 1.0, 0.0]),
];
const HIGHLIGHT_NITS: [f64; 2] = [1000.0, 4000.0];
/// G-B3's neutral translucent content (SDR code values).
const OVERLAYS: [(&str, [f64; 3]); 3] = [
    ("black", [0.0; 3]),
    ("gray 50 %", [0.5; 3]),
    ("white", [1.0; 3]),
];

fn nits(v: f64) -> Nits {
    Nits::new(v).unwrap()
}

fn hdr10() -> OutputColor {
    OutputColor::Hdr10 {
        reference_white: nits(REFERENCE_WHITE),
        display: DisplayLuminance {
            peak: nits(PEAK),
            max_frame_average: nits(MAX_FRAME_AVERAGE),
            min: nits(MIN_LUMINANCE),
        },
    }
}

fn bt709_to_bt2020() -> Mat3 {
    rgb_to_rgb(&Primaries::BT709, &Primaries::BT2020).unwrap()
}

fn bt2020_to_bt709() -> Mat3 {
    rgb_to_rgb(&Primaries::BT2020, &Primaries::BT709).unwrap()
}

/// The light of SDR content: gamma 2.2 decoded, white at the reference white, in BT.2020.
fn sdr_light(code: [f64; 3]) -> [f64; 3] {
    bt709_to_bt2020().apply(code.map(|v| TransferFunction::Gamma22.decode(v) * REFERENCE_WHITE))
}

/// The light of a PQ code value in [0, 1].
fn pq_light(code: [f64; 3]) -> [f64; 3] {
    code.map(|v| TransferFunction::Pq.decode(v) * TransferFunction::PQ_PEAK.get())
}

fn delta_e(a: [f64; 3], b: [f64; 3]) -> f64 {
    delta_e_itp(&Ictcp::from_bt2020_nits(a), &Ictcp::from_bt2020_nits(b))
}

/// `x` rounded to the nearest FP16 (ties to even), as the FP16 scene holds it. Values past
/// FP16's range become infinite.
fn fp16(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let magnitude = x.abs();
    // FP16 keeps 10 fraction bits; below its smallest normal (2^-14) the spacing is 2^-24.
    let exponent = (((magnitude.to_bits() >> 52) & 0x7ff) as i32 - 1023).max(-14);
    let spacing = 2f64.powi(exponent - 10);
    let rounded = (magnitude / spacing).round_ties_even() * spacing;
    let held = if rounded > 65504.0 {
        f64::INFINITY
    } else {
        rounded
    };
    held.copysign(x)
}

/// M1a's clamp of a code value: NaN becomes 0, then [0, 1].
fn clamp_code(v: f64) -> f64 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}

/// The 8-bit SDR code values (not rounded) of light the SDR output shows: BT.709, gamma
/// 2.2, white at the reference white, clamped like M1a's encode.
fn sdr_code(light: [f64; 3]) -> [f64; 3] {
    bt2020_to_bt709()
        .apply(light)
        .map(|v| clamp_code(TransferFunction::Gamma22.encode(v / REFERENCE_WHITE)) * SDR_CODE_MAX)
}

/// The blend space of variant V1: kokeWM's [`BlendSpace`] with BT.2020 primaries, i.e.
/// signed gamma 2.2 of linear BT.2020, 1.0 = reference white, extended range. V3 blends in
/// it too. With it, the HDR10 encode loses kokeWM's BT.709 → BT.2020 matrix and the SDR
/// encode gains a BT.2020 → BT.709 one (M1a's SDR encode is a clamp only).
struct Bt2020BlendSpace;

impl Bt2020BlendSpace {
    /// Display light (linear BT.2020 in cd/m²) to blend-space values.
    fn from_light(light: [f64; 3]) -> [f64; 3] {
        light.map(|v| TransferFunction::Gamma22.encode(v / REFERENCE_WHITE))
    }

    /// `top` with coverage `alpha` over `bottom` (both light), as the scene holds it: the
    /// GPU's premultiplied source-over of the blend-space values.
    fn blend(bottom: [f64; 3], top: [f64; 3], alpha: f64) -> [f64; 3] {
        let (bottom, top) = (Self::from_light(bottom), Self::from_light(top));
        std::array::from_fn(|c| top[c] * alpha + bottom[c] * (1.0 - alpha))
    }

    /// V1's HDR10 encode, kokeWM's without the matrix: NaN and ±∞ to 0, signed gamma 2.2
    /// decode, × reference white / 10000 cd/m², clamp to [0, 1], PQ.
    fn hdr10_encode(blend: [f64; 3]) -> [f64; 3] {
        let scale = REFERENCE_WHITE / TransferFunction::PQ_PEAK.get();
        blend.map(|v| {
            let linear = TransferFunction::Gamma22.decode(sanitize(v));
            TransferFunction::Pq.encode(clamp_code(linear * scale))
        })
    }

    /// V1's SDR encode: NaN and ±∞ to 0, signed gamma 2.2 decode, BT.2020 → BT.709, signed
    /// gamma 2.2 encode, M1a's clamp.
    fn sdr_encode(blend: [f64; 3]) -> [f64; 3] {
        let linear = blend.map(|v| TransferFunction::Gamma22.decode(sanitize(v)));
        bt2020_to_bt709()
            .apply(linear)
            .map(|v| clamp_code(TransferFunction::Gamma22.encode(v)))
    }
}

/// A blend model of the comparison, on the two outputs it is compared on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Model {
    RefWhiteExtended,
    PeakRelative,
    LinearLight,
    /// The blending of variants V1 and V3: source-over in [`Bt2020BlendSpace`].
    Bt2020RefWhiteExtended,
}

impl Model {
    /// The plan's three models (m1b-plan 2.2). G-B3's best model is the best of these.
    const FROZEN: [Model; 3] = [
        Model::RefWhiteExtended,
        Model::PeakRelative,
        Model::LinearLight,
    ];
    /// Every model measured: the plan's three, then the variants' blending.
    const ALL: [Model; 4] = [
        Model::RefWhiteExtended,
        Model::PeakRelative,
        Model::LinearLight,
        Model::Bt2020RefWhiteExtended,
    ];

    fn name(self) -> &'static str {
        match self {
            Model::RefWhiteExtended => "RefWhiteExtended (kokeWM)",
            Model::PeakRelative => "PeakRelative (KWin)",
            Model::LinearLight => "LinearLight",
            Model::Bt2020RefWhiteExtended => "V1/V3: RefWhiteExtended blending in BT.2020",
        }
    }

    /// The model's column name in the G-B3 tables.
    fn short_name(self) -> &'static str {
        match self {
            Model::RefWhiteExtended => "kokeWM",
            Model::PeakRelative => "KWin",
            Model::LinearLight => "linear",
            Model::Bt2020RefWhiteExtended => "V1/V3",
        }
    }

    /// The light the SDR output (BT.709, gamma 2.2, white at the reference white) shows for
    /// `top` with coverage `alpha` over `bottom` (both light), before quantization.
    fn on_sdr_output(self, bottom: [f64; 3], top: [f64; 3], alpha: f64) -> [f64; 3] {
        match self {
            Model::RefWhiteExtended => {
                let blend = RefWhiteExtended::new(nits(REFERENCE_WHITE)).blend(bottom, top, alpha);
                sdr_light(OutputColor::Sdr.encode_plan().apply(blend))
            }
            Model::PeakRelative => PeakRelative::new(&Primaries::BT709, nits(REFERENCE_WHITE))
                .unwrap()
                .composite(bottom, top, alpha),
            Model::LinearLight => LinearLight.composite(bottom, top, alpha),
            Model::Bt2020RefWhiteExtended => sdr_light(Bt2020BlendSpace::sdr_encode(
                Bt2020BlendSpace::blend(bottom, top, alpha),
            )),
        }
    }

    /// The light the HDR10 output shows for `top` with coverage `alpha` over `bottom`,
    /// before quantization.
    fn on_hdr_output(self, bottom: [f64; 3], top: [f64; 3], alpha: f64) -> [f64; 3] {
        match self {
            Model::RefWhiteExtended => {
                let blend = RefWhiteExtended::new(nits(REFERENCE_WHITE)).blend(bottom, top, alpha);
                pq_light(hdr10().encode_plan().apply(blend))
            }
            Model::PeakRelative => PeakRelative::new(&Primaries::BT2020, nits(PEAK))
                .unwrap()
                .composite(bottom, top, alpha),
            Model::LinearLight => LinearLight.composite(bottom, top, alpha),
            Model::Bt2020RefWhiteExtended => pq_light(Bt2020BlendSpace::hdr10_encode(
                Bt2020BlendSpace::blend(bottom, top, alpha),
            )),
        }
    }
}

/// A candidate's FP16 scene for G-B2: the space its composites are held in. Linear blending
/// gives the same light in any primaries, so `LinearLight` is held in two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fp16Scene {
    /// kokeWM's [`BlendSpace`]: BT.709, signed gamma 2.2, 1.0 = reference white.
    KokeWm,
    /// KWin's: gamma 2.2 of BT.2020, 1.0 = the peak, clamped to [0, 1] (what `PeakRelative`
    /// blends in).
    KWin,
    /// Linear BT.709, 1.0 = reference white, extended range: kokeWM's space without its
    /// gamma.
    LinearBt709,
    /// Linear BT.2020, 1.0 = reference white. Variant V2 is this candidate.
    LinearBt2020,
    /// Variant V1: [`Bt2020BlendSpace`] (BT.2020, signed gamma 2.2, 1.0 = reference white).
    V1Bt2020,
    /// Variant V3: kokeWM's [`BlendSpace`] as the scene, blended in [`Bt2020BlendSpace`]
    /// (both operands converted to it, blended, converted back).
    V3Bt709,
}

impl Fp16Scene {
    /// The candidates of the plan's three models.
    const FROZEN: [Fp16Scene; 4] = [
        Fp16Scene::KokeWm,
        Fp16Scene::KWin,
        Fp16Scene::LinearBt709,
        Fp16Scene::LinearBt2020,
    ];
    /// Every candidate: the plan's, then the variants V1 and V3.
    const ALL: [Fp16Scene; 6] = [
        Fp16Scene::KokeWm,
        Fp16Scene::KWin,
        Fp16Scene::LinearBt709,
        Fp16Scene::LinearBt2020,
        Fp16Scene::V1Bt2020,
        Fp16Scene::V3Bt709,
    ];

    /// The model whose composites the scene holds.
    fn model(self) -> Model {
        match self {
            Fp16Scene::KokeWm => Model::RefWhiteExtended,
            Fp16Scene::KWin => Model::PeakRelative,
            Fp16Scene::LinearBt709 | Fp16Scene::LinearBt2020 => Model::LinearLight,
            Fp16Scene::V1Bt2020 | Fp16Scene::V3Bt709 => Model::Bt2020RefWhiteExtended,
        }
    }

    /// The candidate's name: its model, and its scene where the model has two.
    fn name(self) -> &'static str {
        match self {
            Fp16Scene::KokeWm | Fp16Scene::KWin => self.model().name(),
            Fp16Scene::LinearBt709 => "LinearLight, BT.709 FP16",
            Fp16Scene::LinearBt2020 => "LinearLight, BT.2020 FP16",
            Fp16Scene::V1Bt2020 => "V1: RefWhiteExtended, BT.2020 FP16",
            Fp16Scene::V3Bt709 => "V3: BT.2020 blending, kokeWM's BT.709 FP16",
        }
    }

    /// The SDR code (in 8-bit codes, not rounded) the SDR output shows for the SDR content
    /// `light` after the scene has held it through `hold` (each channel). KWin blends SDR
    /// content in gamma 2.2 of BT.709 with 1.0 = the white, which holds it as kokeWM's
    /// scene does.
    fn sdr_held_code(self, light: [f64; 3], hold: impl Fn(f64) -> f64) -> [f64; 3] {
        let gamma = TransferFunction::Gamma22;
        let code = match self {
            Fp16Scene::KokeWm | Fp16Scene::V3Bt709 | Fp16Scene::KWin => {
                let blend = BlendSpace::from_display_nits(
                    bt2020_to_bt709().apply(light),
                    nits(REFERENCE_WHITE),
                );
                OutputColor::Sdr.encode_plan().apply(blend.map(&hold))
            }
            Fp16Scene::LinearBt709 => bt2020_to_bt709()
                .apply(light)
                .map(|v| clamp_code(gamma.encode(hold(v / REFERENCE_WHITE)))),
            Fp16Scene::LinearBt2020 => {
                let held = light.map(|v| hold(v / REFERENCE_WHITE));
                bt2020_to_bt709()
                    .apply(held)
                    .map(|v| clamp_code(gamma.encode(v)))
            }
            Fp16Scene::V1Bt2020 => {
                Bt2020BlendSpace::sdr_encode(Bt2020BlendSpace::from_light(light).map(&hold))
            }
        };
        code.map(|v| v * SDR_CODE_MAX)
    }

    /// The PQ code (in 10-bit codes, not rounded) the HDR10 output shows for `light` after
    /// the scene has held it through `hold` (each channel).
    fn held_code(self, light: [f64; 3], hold: impl Fn(f64) -> f64) -> [f64; 3] {
        let pq = |v: f64| TransferFunction::Pq.encode(v / TransferFunction::PQ_PEAK.get());
        let code = match self {
            Fp16Scene::KokeWm | Fp16Scene::V3Bt709 => {
                let blend = BlendSpace::from_display_nits(
                    bt2020_to_bt709().apply(light),
                    nits(REFERENCE_WHITE),
                );
                hdr10().encode_plan().apply(blend.map(&hold))
            }
            Fp16Scene::V1Bt2020 => {
                Bt2020BlendSpace::hdr10_encode(Bt2020BlendSpace::from_light(light).map(&hold))
            }
            Fp16Scene::KWin => light.map(|v| {
                let gamma = TransferFunction::Gamma22;
                let held = hold(gamma.encode((v / PEAK).clamp(0.0, 1.0)));
                pq(gamma.decode(held) * PEAK)
            }),
            Fp16Scene::LinearBt709 => {
                let held = bt2020_to_bt709()
                    .apply(light)
                    .map(|v| hold(v / REFERENCE_WHITE));
                bt709_to_bt2020()
                    .apply(held)
                    .map(|v| pq(v * REFERENCE_WHITE))
            }
            Fp16Scene::LinearBt2020 => {
                light.map(|v| pq(hold(v / REFERENCE_WHITE) * REFERENCE_WHITE))
            }
        };
        code.map(|v| v * CODE_MAX)
    }
}

/// One G-B1 composite: SDR content over SDR content, on the SDR and the HDR output.
#[derive(Debug, Clone)]
struct ConsistencyRow {
    model: Model,
    bottom: &'static str,
    top: &'static str,
    alpha: f64,
    delta_e: f64,
}

/// One G-B2 stimulus: a color at a signal level, held in FP16 or in f64.
#[derive(Debug, Clone)]
struct PrecisionRow {
    scene: Fp16Scene,
    color: &'static str,
    nits: f64,
    exact: [f64; 3],
    held: [f64; 3],
    /// The largest channel difference, in codes, before quantization.
    codes: f64,
    /// The largest channel difference after rounding both to 10-bit codes.
    quantized: f64,
    delta_e: f64,
}

impl PrecisionRow {
    fn fails(&self) -> bool {
        self.codes > G_B2_MAX_CODES || self.quantized > G_B2_MAX_QUANTIZED_CODES
    }

    /// Whether the channel FP16 moves most is black in BT.2020 (a primary's zero channel).
    fn worst_channel_is_black(&self) -> bool {
        let worst = (0..3)
            .max_by(|&a, &b| {
                let moved = |c: usize| (self.held[c] - self.exact[c]).abs();
                moved(a).total_cmp(&moved(b))
            })
            .unwrap();
        self.exact[worst] < 1.0
    }
}

/// One SDR composite of a model on the SDR output, against M1a's (kokeWM's model, whose SDR
/// output is M1a's encode): what an SDR desktop would see change.
#[derive(Debug, Clone)]
struct LookChangeRow {
    model: Model,
    bottom: &'static str,
    top: &'static str,
    alpha: f64,
    /// M1a's 8-bit codes (not rounded).
    m1a: [f64; 3],
    /// The model's 8-bit codes (not rounded).
    shown: [f64; 3],
    delta_e: f64,
}

impl LookChangeRow {
    /// The largest channel difference after rounding both to 8-bit codes. Codes within
    /// 1e-4 of each other before rounding are the same code: exact halves (α 0.5 of 0 and
    /// 255 is 127.5) otherwise round apart on f64 noise (a BT.709 → BT.2020 → BT.709 round
    /// trip leaves ~1e-17 in a zero channel, which gamma 2.2 turns into ~1e-5 code).
    fn quantized(&self) -> f64 {
        (0..3)
            .filter(|&c| (self.shown[c] - self.m1a[c]).abs() > 1e-4)
            .map(|c| (self.shown[c].round() - self.m1a[c].round()).abs())
            .fold(0.0, f64::max)
    }
}

/// One stimulus of G-B2's SDR mirror: opaque BT.709 content held in a candidate's FP16 scene
/// and shown on the SDR output (8-bit codes), against f64.
#[derive(Debug, Clone)]
struct SdrPrecisionRow {
    scene: Fp16Scene,
    stimulus: String,
    exact: [f64; 3],
    held: [f64; 3],
    /// The largest channel difference, in 8-bit codes, before quantization.
    codes: f64,
    /// The largest channel difference after rounding both to 8-bit codes.
    quantized: f64,
    delta_e: f64,
}

/// One G-B3 case: a neutral overlay with coverage `alpha` over a highlight.
#[derive(Debug, Clone)]
struct HueCase {
    highlight: &'static str,
    nits: f64,
    overlay: &'static str,
    alpha: f64,
    /// The hue change (degrees, signed) of each of the plan's models, in [`Model::FROZEN`]'s
    /// order.
    shifts: [f64; 3],
    /// The hue change of the variants' blending ([`Model::Bt2020RefWhiteExtended`]).
    variant_shift: f64,
}

impl HueCase {
    fn shift(&self, model: Model) -> f64 {
        match Model::FROZEN.iter().position(|&m| m == model) {
            Some(i) => self.shifts[i],
            None => self.variant_shift,
        }
    }

    /// The plan's model with the smallest |hue change| (the first of [`Model::FROZEN`] on a
    /// tie). The variants never count: adding them changes no verdict of the plan's models.
    fn best_model(&self) -> Model {
        Model::FROZEN
            .into_iter()
            .min_by(|&a, &b| self.shift(a).abs().total_cmp(&self.shift(b).abs()))
            .unwrap()
    }

    /// The smallest |hue change| of the plan's models.
    fn best(&self) -> f64 {
        self.shift(self.best_model()).abs()
    }

    /// Whether `model`'s hue change meets the rule: at most 2° or within 0.5° of the best.
    fn meets_rule(&self, model: Model) -> bool {
        let own = self.shift(model).abs();
        own <= G_B3_MAX_DEGREES || own - self.best() <= G_B3_MAX_DEGREES_FROM_BEST
    }
}

/// Whether a hue sequence (starting at α = 0) only rises or only falls.
fn monotone(sequence: &[f64]) -> bool {
    let rising = sequence
        .windows(2)
        .all(|w| w[1] >= w[0] - MONOTONE_TOL_DEGREES);
    let falling = sequence
        .windows(2)
        .all(|w| w[1] <= w[0] + MONOTONE_TOL_DEGREES);
    rising || falling
}

/// G-B2's signal levels: 64 log-spaced from 0.005 to 10000 cd/m², with the levels the
/// plan names.
fn precision_levels() -> Vec<f64> {
    let (low, high) = (0.005f64, 10000.0f64);
    let mut levels: Vec<f64> = (0..64)
        .map(|i| low * (high / low).powf(f64::from(i) / 63.0))
        .collect();
    levels[0] = low;
    levels[63] = high;
    levels.extend([0.1, 1.0, 100.0, REFERENCE_WHITE, 1000.0, PEAK, 4000.0]);
    levels.sort_by(f64::total_cmp);
    levels.dedup();
    levels
}

/// G-B1 for every model: every ordered pair of [`SDR_COLORS`] at every coverage.
fn sdr_consistency() -> Vec<ConsistencyRow> {
    let mut rows = Vec::new();
    for model in Model::ALL {
        for (bottom, bottom_code) in SDR_COLORS {
            for (top, top_code) in SDR_COLORS {
                let (bottom_light, top_light) = (sdr_light(bottom_code), sdr_light(top_code));
                for alpha in ALPHAS {
                    let sdr = model.on_sdr_output(bottom_light, top_light, alpha);
                    let hdr = model.on_hdr_output(bottom_light, top_light, alpha);
                    rows.push(ConsistencyRow {
                        model,
                        bottom,
                        top,
                        alpha,
                        delta_e: delta_e(sdr, hdr),
                    });
                }
            }
        }
    }
    rows
}

/// G-B2 for every FP16 scene.
fn fp16_precision() -> Vec<PrecisionRow> {
    let largest = |d: [f64; 3]| d.into_iter().fold(0.0, f64::max);
    let mut rows = Vec::new();
    for scene in Fp16Scene::ALL {
        for (color, unit) in PRECISION_COLORS {
            for nits in precision_levels() {
                let light = unit.map(|v| v * nits);
                let exact = scene.held_code(light, |v| v);
                let held = scene.held_code(light, fp16);
                let shown = |code: [f64; 3]| pq_light(code.map(|v| v / CODE_MAX));
                rows.push(PrecisionRow {
                    scene,
                    color,
                    nits,
                    exact,
                    held,
                    codes: largest(std::array::from_fn(|c| (held[c] - exact[c]).abs())),
                    quantized: largest(std::array::from_fn(|c| {
                        (held[c].round() - exact[c].round()).abs()
                    })),
                    delta_e: delta_e(shown(exact), shown(held)),
                });
            }
        }
    }
    rows
}

/// G-B3: every overlay at every coverage over every highlight.
fn highlight_hue() -> Vec<HueCase> {
    let mut cases = Vec::new();
    for (highlight, unit) in HIGHLIGHTS {
        for nits in HIGHLIGHT_NITS {
            let bottom = unit.map(|v| v * nits);
            for (overlay, code) in OVERLAYS {
                let top = sdr_light(code);
                for alpha in ALPHAS {
                    // Each model's own highlight (α = 0) is the reference: KWin shows a
                    // highlight above the peak clamped.
                    let shift = |model: Model| {
                        let before = Ictcp::from_bt2020_nits(model.on_hdr_output(bottom, top, 0.0));
                        let after =
                            Ictcp::from_bt2020_nits(model.on_hdr_output(bottom, top, alpha));
                        hue_shift(&before, &after)
                    };
                    cases.push(HueCase {
                        highlight,
                        nits,
                        overlay,
                        alpha,
                        shifts: Model::FROZEN.map(shift),
                        variant_shift: shift(Model::Bt2020RefWhiteExtended),
                    });
                }
            }
        }
    }
    cases
}

/// What an SDR desktop would see change: every G-B1 composite (SDR over SDR) on the SDR
/// output, each model other than kokeWM's against M1a's.
fn sdr_look_change() -> Vec<LookChangeRow> {
    let mut rows = Vec::new();
    for model in Model::ALL
        .into_iter()
        .filter(|&m| m != Model::RefWhiteExtended)
    {
        for (bottom, bottom_code) in SDR_COLORS {
            for (top, top_code) in SDR_COLORS {
                let (bottom_light, top_light) = (sdr_light(bottom_code), sdr_light(top_code));
                for alpha in ALPHAS {
                    let m1a = Model::RefWhiteExtended.on_sdr_output(bottom_light, top_light, alpha);
                    let shown = model.on_sdr_output(bottom_light, top_light, alpha);
                    rows.push(LookChangeRow {
                        model,
                        bottom,
                        top,
                        alpha,
                        m1a: sdr_code(m1a),
                        shown: sdr_code(shown),
                        delta_e: delta_e(m1a, shown),
                    });
                }
            }
        }
    }
    rows
}

/// G-B2's SDR mirror's stimuli (SDR code values): every 8-bit level of BT.709's primaries,
/// secondaries and gray, then [`SDR_COLORS`].
fn sdr_precision_stimuli() -> Vec<(String, [f64; 3])> {
    const HUES: [(&str, [f64; 3]); 7] = [
        ("red", [1.0, 0.0, 0.0]),
        ("green", [0.0, 1.0, 0.0]),
        ("blue", [0.0, 0.0, 1.0]),
        ("cyan", [0.0, 1.0, 1.0]),
        ("magenta", [1.0, 0.0, 1.0]),
        ("yellow", [1.0, 1.0, 0.0]),
        ("gray", [1.0, 1.0, 1.0]),
    ];
    let mut stimuli: Vec<(String, [f64; 3])> = HUES
        .iter()
        .flat_map(|&(name, unit)| {
            (1..=255u8).map(move |k| {
                let level = f64::from(k) / SDR_CODE_MAX;
                (format!("{name} {k}"), unit.map(|v| v * level))
            })
        })
        .collect();
    stimuli.extend(
        SDR_COLORS
            .iter()
            .map(|&(name, code)| (name.to_owned(), code)),
    );
    stimuli
}

/// G-B2's SDR mirror for every candidate: opaque BT.709 content held in its FP16 scene and
/// shown on the SDR output.
fn sdr_fp16_precision() -> Vec<SdrPrecisionRow> {
    let largest = |d: [f64; 3]| d.into_iter().fold(0.0, f64::max);
    let shown = |code: [f64; 3]| sdr_light(code.map(|v| v / SDR_CODE_MAX));
    let mut rows = Vec::new();
    for scene in Fp16Scene::ALL {
        for (stimulus, code) in sdr_precision_stimuli() {
            let light = sdr_light(code);
            let exact = scene.sdr_held_code(light, |v| v);
            let held = scene.sdr_held_code(light, fp16);
            rows.push(SdrPrecisionRow {
                scene,
                stimulus,
                exact,
                held,
                codes: largest(std::array::from_fn(|c| (held[c] - exact[c]).abs())),
                quantized: largest(std::array::from_fn(|c| {
                    (held[c].round() - exact[c].round()).abs()
                })),
                delta_e: delta_e(shown(exact), shown(held)),
            });
        }
    }
    rows
}

/// The comparison's tables and kokeWM's verdict.
struct Comparison {
    consistency: Vec<ConsistencyRow>,
    precision: Vec<PrecisionRow>,
    hue: Vec<HueCase>,
    /// Variants only: the SDR output against M1a's.
    look_change: Vec<LookChangeRow>,
    /// Variants only: G-B2's SDR mirror.
    sdr_precision: Vec<SdrPrecisionRow>,
}

impl Comparison {
    fn compute() -> Self {
        Self {
            consistency: sdr_consistency(),
            precision: fp16_precision(),
            hue: highlight_hue(),
            look_change: sdr_look_change(),
            sdr_precision: sdr_fp16_precision(),
        }
    }

    /// The hue sequences (α = 0, then [`ALPHAS`]) of each highlight and overlay for `model`.
    fn hue_sequences(&self, model: Model) -> Vec<(String, Vec<f64>)> {
        self.hue
            .chunks(ALPHAS.len())
            .map(|chunk| {
                let case = &chunk[0];
                let name = format!(
                    "{} over {} {} cd/m²",
                    case.overlay, case.highlight, case.nits
                );
                let sequence = std::iter::once(0.0)
                    .chain(chunk.iter().map(|c| c.shift(model)))
                    .collect();
                (name, sequence)
            })
            .collect()
    }

    /// The G-B1–G-B3 summary of `scene`'s candidate, judged by the rule as if it were
    /// kokeWM's.
    fn summary(&self, scene: Fp16Scene) -> CandidateSummary {
        let model = scene.model();
        let consistency = self.consistency.iter().filter(|r| r.model == model);
        let precision: Vec<&PrecisionRow> =
            self.precision.iter().filter(|r| r.scene == scene).collect();
        let failing: Vec<&PrecisionRow> = precision.iter().copied().filter(|r| r.fails()).collect();
        let worst_precision = |key: fn(&PrecisionRow) -> f64| {
            precision
                .iter()
                .copied()
                .max_by(|a, b| key(a).total_cmp(&key(b)))
                .cloned()
                .unwrap()
        };
        let shifts: Vec<f64> = self.hue.iter().map(|c| c.shift(model).abs()).collect();
        CandidateSummary {
            scene,
            worst_consistency: consistency
                .max_by(|a, b| a.delta_e.total_cmp(&b.delta_e))
                .cloned()
                .unwrap(),
            worst_codes: worst_precision(|r| r.codes),
            worst_quantized: worst_precision(|r| r.quantized),
            precision_failures: failing.len(),
            precision_failures_in_black: failing
                .iter()
                .filter(|r| r.worst_channel_is_black())
                .count(),
            precision_failure_delta_e: failing.iter().map(|r| r.delta_e).fold(0.0, f64::max),
            precision_count: precision.len(),
            hue_max: shifts.iter().copied().fold(0.0, f64::max),
            hue_mean: shifts.iter().sum::<f64>() / shifts.len() as f64,
            hue_failures: self.hue.iter().filter(|c| !c.meets_rule(model)).count(),
            non_monotone: self
                .hue_sequences(model)
                .into_iter()
                .filter(|(_, s)| !monotone(s))
                .map(|(name, _)| name)
                .collect(),
        }
    }

    /// Why `scene`'s candidate fails the frozen rule, one line per gate it misses; empty if
    /// it meets the rule. [`Fp16Scene::KokeWm`]'s is the verdict.
    fn failures(&self, scene: Fp16Scene) -> Vec<String> {
        let s = self.summary(scene);
        let model = scene.model();
        let mut failures = Vec::new();
        if !s.meets_g_b1() {
            let c = &s.worst_consistency;
            failures.push(format!(
                "G-B1: ΔE_ITP {:.3e} > {G_B1_MAX_DELTA_E:e} ({} over {}, α {})",
                c.delta_e, c.top, c.bottom, c.alpha
            ));
        }
        if !s.meets_g_b2() {
            let (p, q) = (&s.worst_codes, &s.worst_quantized);
            failures.push(format!(
                "G-B2: {} of {} stimuli fail (FP16 moves a PQ code by more than {G_B2_MAX_CODES} \
                 codes before quantization or {G_B2_MAX_QUANTIZED_CODES} after), {} of them in a \
                 channel that is black in BT.2020, with ΔE_ITP up to {:.3}. Worst before \
                 quantization: {:.3} codes at {} {:.4} cd/m² (held {} vs f64 {}); after: {} \
                 codes at {} {:.4} cd/m²",
                s.precision_failures,
                s.precision_count,
                s.precision_failures_in_black,
                s.precision_failure_delta_e,
                p.codes,
                p.color,
                p.nits,
                codes(p.held),
                codes(p.exact),
                q.quantized,
                q.color,
                q.nits
            ));
        }
        if !s.meets_g_b3_angle() {
            let excess = |c: &HueCase| c.shift(model).abs() - c.best();
            let worst = self
                .hue
                .iter()
                .filter(|c| !c.meets_rule(model))
                .max_by(|a, b| excess(a).total_cmp(&excess(b)))
                .unwrap();
            failures.push(format!(
                "G-B3: {} of {} cases change the hue by more than {G_B3_MAX_DEGREES}° and more \
                 than the best model + {G_B3_MAX_DEGREES_FROM_BEST}° (worst: {} α {} over {} {} \
                 cd/m²: {:.2}° vs best {:.2}°, {})",
                s.hue_failures,
                self.hue.len(),
                worst.overlay,
                worst.alpha,
                worst.highlight,
                worst.nits,
                worst.shift(model),
                worst.best(),
                worst.best_model().short_name()
            ));
        }
        if !s.meets_g_b3_monotone() {
            failures.push(format!(
                "G-B3: the hue change is not monotone in α for {}",
                s.non_monotone.join("; ")
            ));
        }
        failures
    }

    /// kokeWM's measured facts: the regression guard's, then the ones only recorded.
    fn kokewm_facts(&self) -> Vec<Fact> {
        let s = self.summary(Fp16Scene::KokeWm);
        let precision: Vec<&PrecisionRow> = self
            .precision
            .iter()
            .filter(|r| r.scene == Fp16Scene::KokeWm)
            .collect();
        let worst_delta_e = precision.iter().map(|r| r.delta_e).fold(0.0, f64::max);
        let neutrals = precision.iter().filter(|r| r.color == "neutral").count();
        let failing_neutrals = precision
            .iter()
            .filter(|r| r.color == "neutral" && r.fails())
            .count();
        let non_monotone = s.non_monotone.len();
        let sequences = self.hue.len() / ALPHAS.len();
        vec![
            Fact::guarded(
                "G-B1 max ΔE_ITP (SDR output vs HDR output)",
                format!("{:.3e}", s.worst_consistency.delta_e),
                format!("≤ {G_B1_MAX_DELTA_E:e}"),
                s.meets_g_b1(),
            ),
            Fact::guarded(
                "G-B2 max ΔE_ITP of a stimulus (FP16 vs f64)",
                format!("{worst_delta_e:.4}"),
                format!("≤ {GUARD_G_B2_MAX_DELTA_E}"),
                worst_delta_e <= GUARD_G_B2_MAX_DELTA_E,
            ),
            Fact::guarded(
                "G-B2 neutral stimuli over the code limits",
                format!("{failing_neutrals} / {neutrals}"),
                "0 of ≥ 1".to_owned(),
                neutrals > 0 && failing_neutrals == 0,
            ),
            Fact::guarded(
                "G-B3 non-monotone sequences",
                format!("{non_monotone} / {sequences}"),
                format!("≤ {GUARD_G_B3_MAX_NON_MONOTONE}"),
                non_monotone <= GUARD_G_B3_MAX_NON_MONOTONE,
            ),
            Fact::recorded(
                "G-B2 stimuli over the code limits (of them, in a channel black in BT.2020)",
                format!(
                    "{} / {} ({})",
                    s.precision_failures, s.precision_count, s.precision_failures_in_black
                ),
            ),
            Fact::recorded(
                "G-B2 max codes pre-q / post-q",
                format!(
                    "{:.3} / {}",
                    s.worst_codes.codes, s.worst_quantized.quantized
                ),
            ),
            Fact::recorded(
                "G-B3 cases over the angle rule",
                format!("{} / {}", s.hue_failures, self.hue.len()),
            ),
            Fact::recorded(
                "G-B3 max / mean |Δh|",
                format!("{:.2}° / {:.2}°", s.hue_max, s.hue_mean),
            ),
        ]
    }

    /// The guarded facts of kokeWM's model that got worse, one line each; empty if the guard
    /// holds.
    fn regressions(&self) -> Vec<String> {
        self.kokewm_facts()
            .into_iter()
            .filter_map(|f| match f.guard {
                Some((limit, false)) => Some(format!("{}: {} (limit {limit})", f.name, f.today)),
                _ => None,
            })
            .collect()
    }

    /// The report (Markdown) and its detail tables (TSV), by file name.
    fn files(&self) -> Vec<(&'static str, String)> {
        vec![
            ("blend_space_report.md", self.markdown()),
            ("g_b1_sdr_consistency.tsv", self.consistency_tsv()),
            ("g_b2_fp16_precision.tsv", self.precision_tsv()),
            ("g_b3_highlight_hue.tsv", self.hue_tsv()),
            ("variants_sdr_look_change.tsv", self.look_change_tsv()),
            ("variants_sdr_fp16_precision.tsv", self.sdr_precision_tsv()),
        ]
    }

    fn markdown(&self) -> String {
        let mut md = String::new();
        let failures = self.failures(Fp16Scene::KokeWm);
        let summaries = Fp16Scene::ALL.map(|s| self.summary(s));
        let w = &mut md;
        writeln!(w, "# M1b C2: blend-space comparison (G-B1–G-B3)\n").unwrap();
        writeln!(
            w,
            "Generated by `cargo test -p koke-color --test blend_space_report` (deterministic, \
             f64). Rule and thresholds: m1b-plan 2.2, frozen in P0 (chapter 12, decision 4). \
             The test asserts the regression guard below, not the rule.\n"
        )
        .unwrap();
        writeln!(w, "## Verdict and decision\n").unwrap();
        if failures.is_empty() {
            writeln!(
                w,
                "kokeWM's `RefWhiteExtended` **meets** the rule frozen in P0 (G-B1–G-B3).\n"
            )
            .unwrap();
        } else {
            writeln!(
                w,
                "kokeWM's `RefWhiteExtended` **fails the rule frozen in P0** (m1b-plan 2.2):\n"
            )
            .unwrap();
            for failure in &failures {
                writeln!(w, "- {failure}").unwrap();
            }
            writeln!(w).unwrap();
        }
        let meeting: Vec<&str> = summaries
            .iter()
            .filter(|s| s.meets_rule())
            .map(|s| s.scene.name())
            .collect();
        if meeting.is_empty() {
            write!(
                w,
                "No candidate meets the rule (\"Every candidate under the same rule\" below)"
            )
            .unwrap();
        } else {
            write!(w, "Candidates that meet the rule: {}", meeting.join(", ")).unwrap();
        }
        if summaries.iter().any(|s| s.meets_g_b3_angle()) {
            writeln!(w, ".\n").unwrap();
        } else {
            writeln!(
                w,
                ", and G-B3's angle criterion fails every one of them, so it does not \
                 discriminate.\n"
            )
            .unwrap();
        }
        writeln!(
            w,
            "**Decision (user, 2026-10-02):** the blend space stays ADR-004 (BT.709, signed \
             gamma 2.2, 1.0 = reference white, extended range). kokeWM's specific weakness, the \
             hue of translucent overlays over BT.2020-saturated HDR highlights not being \
             monotone in α, is revisited in M5. The test records the rule and asserts the \
             regression guard instead.\n"
        )
        .unwrap();
        writeln!(w, "## Regression guard (kokeWM)\n").unwrap();
        writeln!(
            w,
            "The facts measured when the decision was made that must not get worse, then the \
             ones recorded only.\n"
        )
        .unwrap();
        writeln!(w, "| fact | today | limit | holds |").unwrap();
        writeln!(w, "|---|---|---|---|").unwrap();
        for fact in self.kokewm_facts() {
            let (limit, holds) = match &fact.guard {
                Some((limit, true)) => (limit.as_str(), "yes"),
                Some((limit, false)) => (limit.as_str(), "**no**"),
                None => ("recorded", "–"),
            };
            writeln!(
                w,
                "| {} | {} | {limit} | {holds} |",
                fact.name.replace('|', "\\|"),
                fact.today
            )
            .unwrap();
        }
        self.decision_notes(w, &summaries);
        self.variant_notes(w, &summaries);

        writeln!(w, "\n## Setup\n").unwrap();
        writeln!(
            w,
            "- Outputs: SDR (BT.709, gamma 2.2, white {REFERENCE_WHITE} cd/m²) and HDR10 \
             (BT.2020, PQ, reference white {REFERENCE_WHITE} cd/m², DP-2's EDID: peak {PEAK}, \
             frame average {MAX_FRAME_AVERAGE}, min {MIN_LUMINANCE} cd/m²).\n\
             - Models (koke-color `blend_models`): `RefWhiteExtended` (kokeWM: BT.709, signed \
             gamma 2.2, 1.0 = reference white, extended range, shown through `EncodePlan`), \
             `PeakRelative` (KWin: gamma 2.2 of the output's primaries, 1.0 = the peak on HDR \
             and the white on SDR, clamped to [0, 1]), `LinearLight`. `PeakRelative` follows \
             KWin 6.7.5's installed shader (colormanagement.glsl: light clamped per channel to \
             [0, max] in the blending primaries, gamma 2.2 relative to the blending range, \
             premultiplied blend of the encoded values) without its min-luminance offset and \
             without tone mapping. KWin chooses per surface: when the maximum luminance the \
             surface's source declares exceeds 1.01 × the display's ({:.0} cd/m²), it tone \
             maps the whole surface with a modified Reinhard curve on the ICtCp intensity, \
             which changes every luminance of the surface, not only the levels above the \
             peak; otherwise it clips, as the model does. So the KWin column is KWin for a \
             highlight whose source declares at most {:.0} cd/m²; a 4000 cd/m² highlight \
             always comes from a source KWin tone maps, and a 1000 cd/m² one does too if its \
             source declares more (KWin then draws it darker than the column). The blending \
             primaries and range are set in KWin's C++, not available locally, and follow \
             ADR-004 (BT.2020, 0 to the peak).\n\
             - Light is linear BT.2020 in cd/m²; ΔE_ITP and hue angles are ITU-R BT.2124 / \
             BT.2100 ICtCp (koke-color `metrics`). Codes are 10-bit PQ codes (0–1023).\n\
             - G-B1: every ordered pair of {} SDR colors at α {ALPHAS:?}, ΔE_ITP between the \
             light of the SDR and the HDR output.\n\
             - G-B2: neutral and BT.2020 primaries at {} signal levels from 0.005 to 10000 \
             cd/m², each channel's PQ code after the candidate's FP16 scene held the color in \
             FP16 vs in f64. FP16 scenes: kokeWM's blend space; KWin's (BT.2020, gamma 2.2, \
             1.0 = peak, clamped); for LinearLight both linear BT.709 (extended range) and \
             linear BT.2020, 1.0 = reference white. FP16 rounds to nearest even here; Vulkan \
             leaves the rounding of conversions to FP16 undefined (an implementation may \
             round toward zero).\n\
             - G-B3: neutral SDR overlays (black, gray 50 %, white) at α {ALPHAS:?} over BT.2020 \
             red and green highlights of {HIGHLIGHT_NITS:?} cd/m² signal (channel value) on the \
             HDR output; hue change from the model's own highlight (α = 0). A case passes for \
             a candidate if |Δh| ≤ {G_B3_MAX_DEGREES}° or |Δh| − best |Δh| ≤ \
             {G_B3_MAX_DEGREES_FROM_BEST}°, where the best is the smallest |Δh| of the three \
             models in that case; every overlay's sequence over α must be monotone.",
            KWIN_TONE_MAP_ABOVE * PEAK,
            KWIN_TONE_MAP_ABOVE * PEAK,
            SDR_COLORS.len(),
            precision_levels().len()
        )
        .unwrap();

        writeln!(w, "\n## Per candidate\n").unwrap();
        writeln!(
            w,
            "| candidate | G-B1 max ΔE_ITP | G-B2 max codes (pre-q) | G-B2 max codes (post-q) | \
             G-B2 failing stimuli | G-B3 max \\|Δh\\| | G-B3 mean \\|Δh\\| | G-B3 cases over \
             the rule | G-B3 non-monotone sequences |"
        )
        .unwrap();
        writeln!(w, "|---|---|---|---|---|---|---|---|---|").unwrap();
        for s in &summaries {
            writeln!(
                w,
                "| {} | {:.3e} | {:.3} | {} | {} / {} | {:.2}° | {:.2}° | {} / {} | {} / {} |",
                s.scene.name(),
                s.worst_consistency.delta_e,
                s.worst_codes.codes,
                s.worst_quantized.quantized,
                s.precision_failures,
                s.precision_count,
                s.hue_max,
                s.hue_mean,
                s.hue_failures,
                self.hue.len(),
                s.non_monotone.len(),
                self.hue.len() / ALPHAS.len()
            )
            .unwrap();
        }

        writeln!(w, "\n## G-B1: SDR consistency (before quantization)\n").unwrap();
        writeln!(w, "| model | max ΔE_ITP | mean ΔE_ITP | worst composite |").unwrap();
        writeln!(w, "|---|---|---|---|").unwrap();
        for model in Model::ALL {
            let rows: Vec<&ConsistencyRow> = self
                .consistency
                .iter()
                .filter(|r| r.model == model)
                .collect();
            let mean = rows.iter().map(|r| r.delta_e).sum::<f64>() / rows.len() as f64;
            let c = rows
                .iter()
                .max_by(|a, b| a.delta_e.total_cmp(&b.delta_e))
                .unwrap();
            writeln!(
                w,
                "| {} | {:.3e} | {:.3e} | {} over {}, α {} |",
                model.name(),
                c.delta_e,
                mean,
                c.top,
                c.bottom,
                c.alpha
            )
            .unwrap();
        }

        writeln!(w, "\n## G-B2: FP16 precision (10-bit PQ codes)\n").unwrap();
        writeln!(
            w,
            "| candidate | color | max \\|Δcode\\| pre-q | at cd/m² | held vs f64 codes there | \
             max \\|Δcode\\| post-q | max ΔE_ITP | failing levels |"
        )
        .unwrap();
        writeln!(w, "|---|---|---|---|---|---|---|---|").unwrap();
        for scene in Fp16Scene::ALL {
            for (color, _) in PRECISION_COLORS {
                let rows: Vec<&PrecisionRow> = self
                    .precision
                    .iter()
                    .filter(|r| r.scene == scene && r.color == color)
                    .collect();
                let worst = rows
                    .iter()
                    .max_by(|a, b| a.codes.total_cmp(&b.codes))
                    .unwrap();
                let quantized = rows.iter().map(|r| r.quantized).fold(0.0, f64::max);
                let delta_e = rows.iter().map(|r| r.delta_e).fold(0.0, f64::max);
                let failing = rows.iter().filter(|r| r.fails()).count();
                writeln!(
                    w,
                    "| {} | {color} | {:.3} | {:.4} | {} vs {} | {} | {:.4} | {failing} / {} |",
                    scene.name(),
                    worst.codes,
                    worst.nits,
                    codes(worst.held),
                    codes(worst.exact),
                    quantized,
                    delta_e,
                    rows.len()
                )
                .unwrap();
            }
        }

        writeln!(
            w,
            "\n## G-B3: hue change over highlights (ICtCp, degrees)\n"
        )
        .unwrap();
        writeln!(
            w,
            "| highlight | cd/m² | overlay | α | kokeWM | KWin | linear | best \\|Δh\\| | best \
             model | kokeWM passes | V1/V3 (variant) | V1/V3 passes |"
        )
        .unwrap();
        writeln!(w, "|---|---|---|---|---|---|---|---|---|---|---|---|").unwrap();
        let passes = |meets: bool| if meets { "yes" } else { "**no**" };
        for c in &self.hue {
            writeln!(
                w,
                "| {} | {} | {} | {} | {:.2} | {:.2} | {:.2} | {:.2} | {} | {} | {:.2} | {} |",
                c.highlight,
                c.nits,
                c.overlay,
                c.alpha,
                c.shift(Model::RefWhiteExtended),
                c.shift(Model::PeakRelative),
                c.shift(Model::LinearLight),
                c.best(),
                c.best_model().short_name(),
                passes(c.meets_rule(Model::RefWhiteExtended)),
                c.shift(Model::Bt2020RefWhiteExtended),
                passes(c.meets_rule(Model::Bt2020RefWhiteExtended))
            )
            .unwrap();
        }
        writeln!(
            w,
            "\nThe best |Δh| and best model are of the plan's three models; the variant column \
             is judged against them."
        )
        .unwrap();
        writeln!(w, "\n### Monotone in α (sequence α = 0, {ALPHAS:?})\n").unwrap();
        writeln!(
            w,
            "| overlay and highlight | kokeWM | KWin | linear | V1/V3 (variant) |"
        )
        .unwrap();
        writeln!(w, "|---|---|---|---|---|").unwrap();
        let cell = |s: &[f64]| {
            let values: Vec<String> = s.iter().map(|v| format!("{v:.2}")).collect();
            let mark = if monotone(s) { "" } else { " **not monotone**" };
            format!("{}{mark}", values.join(", "))
        };
        let [kokewm, kwin, linear, variant] = Model::ALL.map(|m| self.hue_sequences(m));
        for (i, (name, k)) in kokewm.iter().enumerate() {
            writeln!(
                w,
                "| {name} | {} | {} | {} | {} |",
                cell(k),
                cell(&kwin[i].1),
                cell(&linear[i].1),
                cell(&variant[i].1)
            )
            .unwrap();
        }
        md
    }

    /// What the decision needs beyond kokeWM's verdict: every candidate judged by the same
    /// rule, which model G-B3 finds best, and what decides G-B2.
    fn decision_notes(&self, w: &mut String, summaries: &[CandidateSummary]) {
        let candidate = |scene| summaries.iter().find(|s| s.scene == scene).unwrap();
        let mark = |meets: bool, detail: String| {
            if meets {
                format!("yes ({detail})")
            } else {
                format!("**no** ({detail})")
            }
        };
        writeln!(w, "\n## Every candidate under the same rule\n").unwrap();
        writeln!(
            w,
            "| candidate | G-B1 (max ΔE_ITP) | G-B2 (failing stimuli) | G-B3 angle (cases over \
             the rule) | G-B3 monotone (sequences that are not) | meets G-B1–G-B3 |"
        )
        .unwrap();
        writeln!(w, "|---|---|---|---|---|---|").unwrap();
        for s in summaries {
            writeln!(
                w,
                "| {} | {} | {} | {} | {} | {} |",
                s.scene.name(),
                mark(
                    s.meets_g_b1(),
                    format!("{:.3e}", s.worst_consistency.delta_e)
                ),
                mark(
                    s.meets_g_b2(),
                    format!("{} / {}", s.precision_failures, s.precision_count)
                ),
                mark(
                    s.meets_g_b3_angle(),
                    format!("{} / {}", s.hue_failures, self.hue.len())
                ),
                mark(
                    s.meets_g_b3_monotone(),
                    format!(
                        "{} / {}",
                        s.non_monotone.len(),
                        self.hue.len() / ALPHAS.len()
                    )
                ),
                if s.meets_rule() { "yes" } else { "**no**" }
            )
            .unwrap();
        }
        writeln!(w).unwrap();
        writeln!(
            w,
            "- The plan requires G-B1 of kokeWM only and records the others'; the table judges \
             every candidate by kokeWM's rule."
        )
        .unwrap();

        let meeting_angle: Vec<&str> = summaries
            .iter()
            .filter(|s| Fp16Scene::FROZEN.contains(&s.scene) && s.meets_g_b3_angle())
            .map(|s| s.scene.name())
            .collect();
        if meeting_angle.is_empty() {
            writeln!(
                w,
                "- No candidate meets G-B3's angle rule, so the rule's fallback (a new ADR with \
                 \"G-B3's best model\") names no model that passes G-B3."
            )
            .unwrap();
        } else {
            writeln!(
                w,
                "- G-B3's angle rule is met by: {}.",
                meeting_angle.join(", ")
            )
            .unwrap();
        }
        let best_counts: Vec<String> = Model::FROZEN
            .iter()
            .map(|&m| {
                let count = self.hue.iter().filter(|c| c.best_model() == m).count();
                format!("{}'s in {count}", m.short_name())
            })
            .collect();
        let black: Vec<&HueCase> = self.hue.iter().filter(|c| c.overlay == "black").collect();
        let black_linear = black
            .iter()
            .filter(|c| c.best_model() == Model::LinearLight)
            .count();
        writeln!(
            w,
            "- G-B3's best model exists per case only: the smallest |Δh| of the {} cases is {} \
             (linear's in {black_linear} of the {} black overlays).",
            self.hue.len(),
            best_counts.join(", "),
            black.len()
        )
        .unwrap();

        let (kokewm, bt709, bt2020) = (
            candidate(Fp16Scene::KokeWm),
            candidate(Fp16Scene::LinearBt709),
            candidate(Fp16Scene::LinearBt2020),
        );
        let verdict = |s: &CandidateSummary| if s.meets_g_b2() { "meets" } else { "fails" };
        writeln!(
            w,
            "- G-B2 depends on the FP16 scene's primaries, not on the blending: LinearLight \
             shows the same light in either scene, and it {} G-B2 in a BT.709 scene ({} / {} \
             stimuli fail, worst {:.3} codes) and {} it in a BT.2020 scene ({} / {}, worst \
             {:.3} codes). Of the failing stimuli of the BT.709 scenes, kokeWM's {} of {} and \
             linear's {} of {} move a channel that is black in BT.2020.",
            verdict(bt709),
            bt709.precision_failures,
            bt709.precision_count,
            bt709.worst_codes.codes,
            verdict(bt2020),
            bt2020.precision_failures,
            bt2020.precision_count,
            bt2020.worst_codes.codes,
            kokewm.precision_failures_in_black,
            kokewm.precision_failures,
            bt709.precision_failures_in_black,
            bt709.precision_failures
        )
        .unwrap();
    }

    /// The variants asked for after C2 (V1–V3) next to the plan's kokeWM and KWin, and what
    /// they change on the SDR output.
    fn variant_notes(&self, w: &mut String, summaries: &[CandidateSummary]) {
        let candidate = |scene| summaries.iter().find(|s| s.scene == scene).unwrap();
        let variant = Model::Bt2020RefWhiteExtended;
        writeln!(w, "\n## Variants measured after C2 (V1–V3)\n").unwrap();
        writeln!(
            w,
            "Asked for after kokeWM's model failed; not models of the plan. Same harness, \
             metrics, thresholds and rule. G-B3's best model stays the best of the plan's three \
             (kokeWM, KWin, linear), so no row of the plan's candidates changes; each variant is \
             judged against that best.\n\n\
             - **V1**: kokeWM's model with BT.2020 primaries: FP16 scene in signed gamma 2.2 of \
             linear BT.2020, 1.0 = reference white, extended range. SDR content enters the scene \
             through gamma 2.2 decode, BT.709 → BT.2020, gamma 2.2 encode (the identity in \
             kokeWM's model). HDR10 encode: kokeWM's without its matrix (gamma 2.2 decode, × \
             reference white / 10000 cd/m², clamp, PQ). SDR encode: gamma 2.2 decode, **BT.2020 \
             → BT.709 matrix**, gamma 2.2 encode, then M1a's clamp (M1a's SDR encode is the \
             clamp alone).\n\
             - **V2**: linear light in BT.2020 FP16, 1.0 = reference white: the existing row \
             `{}` (same model and scene, reused). SDR content enters through gamma 2.2 decode \
             and BT.709 → BT.2020; HDR10 encode: × reference white / 10000 cd/m², clamp, PQ; \
             SDR encode: BT.2020 → BT.709, gamma 2.2 encode, clamp.\n\
             - **V3**: kokeWM's FP16 scene (BT.709, signed gamma 2.2, 1.0 = reference white) \
             with V1's blending: both operands converted to BT.2020 gamma 2.2, blended, the \
             result converted back. Before FP16 it shows V1's light exactly, so its G-B1 and \
             G-B3 are V1's; it holds colors in kokeWM's scene, so its G-B2 is kokeWM's. Encodes \
             unchanged; the blend is not the fixed-function premultiplied blend (it needs the \
             destination in the shader).\n",
            Fp16Scene::LinearBt2020.name()
        )
        .unwrap();

        writeln!(
            w,
            "| candidate | FP16 scene | blending in | G-B1 max ΔE_ITP | G-B2 failing stimuli \
             (worst codes pre-q / post-q; max ΔE_ITP of a failing one) | G-B3 cases over the \
             rule (max \\|Δh\\|) | G-B3 non-monotone sequences | meets G-B1–G-B3 |"
        )
        .unwrap();
        writeln!(w, "|---|---|---|---|---|---|---|---|").unwrap();
        let rows = [
            (
                Fp16Scene::KokeWm,
                "kokeWM (plan)",
                "BT.709 gamma 2.2, 1.0 = ref. white",
                "the scene",
            ),
            (
                Fp16Scene::KWin,
                "KWin (plan)",
                "BT.2020 gamma 2.2, 1.0 = peak, clamped",
                "the scene",
            ),
            (
                Fp16Scene::V1Bt2020,
                "V1",
                "BT.2020 gamma 2.2, 1.0 = ref. white",
                "the scene",
            ),
            (
                Fp16Scene::LinearBt2020,
                "V2 (= LinearLight, BT.2020 FP16)",
                "BT.2020 linear, 1.0 = ref. white",
                "the scene",
            ),
            (
                Fp16Scene::V3Bt709,
                "V3",
                "BT.709 gamma 2.2, 1.0 = ref. white",
                "BT.2020 gamma 2.2 (V1's)",
            ),
        ];
        let mark = |meets: bool, detail: String| {
            if meets {
                format!("yes ({detail})")
            } else {
                format!("**no** ({detail})")
            }
        };
        for (scene, label, storage, blending) in rows {
            let s = candidate(scene);
            writeln!(
                w,
                "| {label} | {storage} | {blending} | {} | {} | {} | {} | {} |",
                mark(
                    s.meets_g_b1(),
                    format!("{:.3e}", s.worst_consistency.delta_e)
                ),
                mark(
                    s.meets_g_b2(),
                    format!(
                        "{} / {}; {:.3} / {}; {:.3}",
                        s.precision_failures,
                        s.precision_count,
                        s.worst_codes.codes,
                        s.worst_quantized.quantized,
                        s.precision_failure_delta_e
                    )
                ),
                mark(
                    s.meets_g_b3_angle(),
                    format!("{} / {}, {:.2}°", s.hue_failures, self.hue.len(), s.hue_max)
                ),
                mark(
                    s.meets_g_b3_monotone(),
                    format!(
                        "{} / {}",
                        s.non_monotone.len(),
                        self.hue.len() / ALPHAS.len()
                    )
                ),
                if s.meets_rule() { "yes" } else { "**no**" }
            )
            .unwrap();
        }
        writeln!(w).unwrap();

        let v1 = candidate(Fp16Scene::V1Bt2020);
        let consistency: Vec<&ConsistencyRow> = self
            .consistency
            .iter()
            .filter(|r| r.model == variant)
            .collect();
        let nonzero: Vec<&&ConsistencyRow> = consistency
            .iter()
            .filter(|r| r.delta_e > G_B1_MAX_DELTA_E)
            .collect();
        // The composite in linear BT.709 (1.0 = SDR white), which the SDR output clamps.
        let bt709_linear = |r: &ConsistencyRow| {
            let code = |name: &str| SDR_COLORS.iter().find(|(n, _)| *n == name).unwrap().1;
            let blend =
                Bt2020BlendSpace::blend(sdr_light(code(r.bottom)), sdr_light(code(r.top)), r.alpha);
            bt2020_to_bt709().apply(blend.map(|v| TransferFunction::Gamma22.decode(v)))
        };
        let above_white = nonzero
            .iter()
            .filter(|r| bt709_linear(r).iter().any(|&v| v > 1.0))
            .count();
        let outside_gamut = nonzero
            .iter()
            .filter(|r| bt709_linear(r).iter().any(|&v| v < 0.0))
            .count();
        let c = &v1.worst_consistency;
        writeln!(
            w,
            "- G-B1 of V1/V3: {} of {} composites exceed {G_B1_MAX_DELTA_E:e} (worst {:.3e}: {} \
             over {}, α {}, whose BT.709 linear light is {}). SDR content blended in BT.2020 \
             gamma 2.2 leaves the SDR range: of those composites, {above_white} have a BT.709 \
             channel above SDR white and {outside_gamut} one below 0 (outside BT.709). The SDR \
             output clamps them; the HDR output does not.",
            nonzero.len(),
            consistency.len(),
            c.delta_e,
            c.top,
            c.bottom,
            c.alpha,
            {
                let [r, g, b] = bt709_linear(c);
                format!("({r:.4}, {g:.4}, {b:.4})")
            }
        )
        .unwrap();
        let below_peak: Vec<&HueCase> = self.hue.iter().filter(|c| c.nits < PEAK).collect();
        let kwin_gap = below_peak
            .iter()
            .map(|c| (c.shift(variant) - c.shift(Model::PeakRelative)).abs())
            .fold(0.0, f64::max);
        let above_gap = self
            .hue
            .iter()
            .filter(|c| c.nits >= PEAK)
            .map(|c| (c.shift(variant) - c.shift(Model::PeakRelative)).abs())
            .fold(0.0, f64::max);
        writeln!(
            w,
            "- G-B3 of V1/V3 on the HDR output is KWin's wherever KWin does not clamp: over the \
             {} cases below the peak the two differ by at most {kwin_gap:.1e}° (gamma 2.2 \
             blending is scale-invariant, so 1.0 = reference white or = peak gives the same \
             light; both blend in BT.2020). Above the peak (4000 cd/m², KWin clamps the \
             highlight) they differ by up to {above_gap:.2}°.",
            below_peak.len()
        )
        .unwrap();
        let failing: Vec<&HueCase> = self.hue.iter().filter(|c| !c.meets_rule(variant)).collect();
        let best_of_failing: Vec<String> = Model::FROZEN
            .iter()
            .map(|&m| {
                let n = failing.iter().filter(|c| c.best_model() == m).count();
                format!("{}'s in {n}", m.short_name())
            })
            .collect();
        let beats_best = self
            .hue
            .iter()
            .filter(|c| c.shift(variant).abs() < c.best())
            .count();
        writeln!(
            w,
            "- Of V1/V3's {} cases over the G-B3 rule, the plan's best model is {}. V1/V3 \
             changes the hue less than the plan's best model in {beats_best} of {} cases (had \
             the variants counted toward the best, those cases would tighten the bar for the \
             plan's models; they do not count).",
            failing.len(),
            best_of_failing.join(", "),
            self.hue.len()
        )
        .unwrap();

        writeln!(
            w,
            "\n### SDR desktops: SDR over SDR on the SDR output, against M1a\n\n\
             Every G-B1 composite ({} SDR colors, ordered pairs, α {ALPHAS:?}) on the SDR output \
             (before quantization), against kokeWM's model, whose SDR output is M1a's. 8-bit \
             codes are M1a's → the model's, rounded.\n",
            SDR_COLORS.len()
        )
        .unwrap();
        writeln!(
            w,
            "| model | max ΔE_ITP | mean ΔE_ITP | composites over 1 ΔE_ITP | composites with an \
             8-bit code changed | max \\|Δcode\\| (8-bit) | worst composite |"
        )
        .unwrap();
        writeln!(w, "|---|---|---|---|---|---|---|").unwrap();
        let rounded = |code: [f64; 3]| {
            let [r, g, b] = code.map(f64::round);
            format!("({r}, {g}, {b})")
        };
        let look_models = [
            (variant, "V1 / V3"),
            (Model::LinearLight, "V2 (LinearLight)"),
            (Model::PeakRelative, "KWin (plan)"),
        ];
        for (model, label) in look_models {
            let rows: Vec<&LookChangeRow> = self
                .look_change
                .iter()
                .filter(|r| r.model == model)
                .collect();
            let worst = rows
                .iter()
                .max_by(|a, b| a.delta_e.total_cmp(&b.delta_e))
                .unwrap();
            let worst_cell = if worst.delta_e > 1e-3 {
                format!(
                    "{} over {}, α {}: {} → {}",
                    worst.top,
                    worst.bottom,
                    worst.alpha,
                    rounded(worst.m1a),
                    rounded(worst.shown)
                )
            } else {
                "none (ΔE_ITP ≤ 1e-3 everywhere)".to_owned()
            };
            writeln!(
                w,
                "| {label} | {:.3} | {:.3} | {} / {n} | {} / {n} | {} | {worst_cell} |",
                worst.delta_e,
                rows.iter().map(|r| r.delta_e).sum::<f64>() / rows.len() as f64,
                rows.iter().filter(|r| r.delta_e > 1.0).count(),
                rows.iter().filter(|r| r.quantized() > 0.0).count(),
                rows.iter().map(|r| r.quantized()).fold(0.0, f64::max),
                n = rows.len()
            )
            .unwrap();
        }
        // Neutral within 2 codes: black, white and the grays (#f6f5f4 included).
        let neutral = |name: &str| {
            let code = SDR_COLORS.iter().find(|(n, _)| *n == name).unwrap().1;
            let (min, max) = (
                code.iter().copied().fold(1.0, f64::min),
                code.iter().copied().fold(0.0, f64::max),
            );
            max - min <= 2.0 / SDR_CODE_MAX
        };
        /// Whether a composite belongs to a class, from whether its top and its bottom are
        /// neutral.
        type PairClass = fn(bool, bool) -> bool;
        let classes: [(&str, PairClass); 3] = [
            ("both neutral", |top, bottom| top && bottom),
            ("neutral over chromatic", |top, bottom| top && !bottom),
            ("chromatic over anything", |top, _| !top),
        ];
        writeln!(
            w,
            "\nBy pair (neutral = black, white and the grays, #f6f5f4 included): max / mean \
             ΔE_ITP, composites over 1.\n"
        )
        .unwrap();
        writeln!(
            w,
            "| model | {} |",
            classes.map(|(name, _)| name).join(" | ")
        )
        .unwrap();
        writeln!(w, "|---|---|---|---|").unwrap();
        for (model, label) in look_models {
            let cells = classes.map(|(_, member)| {
                let rows: Vec<&LookChangeRow> = self
                    .look_change
                    .iter()
                    .filter(|r| r.model == model && member(neutral(r.top), neutral(r.bottom)))
                    .collect();
                format!(
                    "{:.3} / {:.3}, {} of {}",
                    rows.iter().map(|r| r.delta_e).fold(0.0, f64::max),
                    rows.iter().map(|r| r.delta_e).sum::<f64>() / rows.len() as f64,
                    rows.iter().filter(|r| r.delta_e > 1.0).count(),
                    rows.len()
                )
            });
            writeln!(w, "| {label} | {} |", cells.join(" | ")).unwrap();
        }

        let mut v1_rows: Vec<&LookChangeRow> = self
            .look_change
            .iter()
            .filter(|r| r.model == variant)
            .collect();
        v1_rows.sort_by(|a, b| b.delta_e.total_cmp(&a.delta_e));
        writeln!(
            w,
            "\nV1 / V3's largest changes (8-bit codes, M1a's → V1's):\n"
        )
        .unwrap();
        writeln!(w, "| composite | M1a | V1 / V3 | ΔE_ITP |").unwrap();
        writeln!(w, "|---|---|---|---|").unwrap();
        for r in v1_rows.iter().take(10) {
            writeln!(
                w,
                "| {} over {}, α {} | {} | {} | {:.3} |",
                r.top,
                r.bottom,
                r.alpha,
                rounded(r.m1a),
                rounded(r.shown),
                r.delta_e
            )
            .unwrap();
        }

        let stimuli = sdr_precision_stimuli().len();
        writeln!(
            w,
            "\n### G-B2's mirror on the SDR output (recorded, not a gate)\n\n\
             Opaque BT.709 content held in each candidate's FP16 scene (through the conversion \
             into the scene, FP16 rounding to nearest even, and the scene's SDR encode) vs in \
             f64, in 8-bit codes: every 8-bit level of BT.709's red, green, blue, cyan, magenta, \
             yellow and gray, and the {} SDR colors ({stimuli} stimuli). M1a's SDR goldens \
             require opaque pixels to be exact.\n",
            SDR_COLORS.len()
        )
        .unwrap();
        writeln!(
            w,
            "| candidate | max \\|Δcode\\| pre-q | max \\|Δcode\\| post-q | stimuli whose 8-bit \
             code changes | max ΔE_ITP | worst stimulus (held vs f64 codes) |"
        )
        .unwrap();
        writeln!(w, "|---|---|---|---|---|---|").unwrap();
        for scene in Fp16Scene::ALL {
            let rows: Vec<&SdrPrecisionRow> = self
                .sdr_precision
                .iter()
                .filter(|r| r.scene == scene)
                .collect();
            let worst = rows
                .iter()
                .max_by(|a, b| a.codes.total_cmp(&b.codes))
                .unwrap();
            writeln!(
                w,
                "| {} | {:.3} | {} | {} / {} | {:.4} | {}: {} vs {} |",
                scene.name(),
                worst.codes,
                rows.iter().map(|r| r.quantized).fold(0.0, f64::max),
                rows.iter().filter(|r| r.quantized > 0.0).count(),
                rows.len(),
                rows.iter().map(|r| r.delta_e).fold(0.0, f64::max),
                worst.stimulus,
                codes(worst.held),
                codes(worst.exact)
            )
            .unwrap();
        }
    }

    fn look_change_tsv(&self) -> String {
        let mut tsv = String::from(
            "model\tbottom\ttop\talpha\tm1a_r\tm1a_g\tm1a_b\tmodel_r\tmodel_g\tmodel_b\t\
             max_quantized_codes\tdelta_e_itp\n",
        );
        for r in &self.look_change {
            writeln!(
                tsv,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:e}",
                r.model.name(),
                r.bottom,
                r.top,
                r.alpha,
                r.m1a[0],
                r.m1a[1],
                r.m1a[2],
                r.shown[0],
                r.shown[1],
                r.shown[2],
                r.quantized(),
                r.delta_e
            )
            .unwrap();
        }
        tsv
    }

    fn sdr_precision_tsv(&self) -> String {
        let mut tsv = String::from(
            "candidate\tstimulus\tf64_r\tf64_g\tf64_b\tfp16_r\tfp16_g\tfp16_b\tmax_codes\t\
             max_quantized_codes\tdelta_e_itp\n",
        );
        for r in &self.sdr_precision {
            writeln!(
                tsv,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:e}",
                r.scene.name(),
                r.stimulus,
                r.exact[0],
                r.exact[1],
                r.exact[2],
                r.held[0],
                r.held[1],
                r.held[2],
                r.codes,
                r.quantized,
                r.delta_e
            )
            .unwrap();
        }
        tsv
    }

    fn consistency_tsv(&self) -> String {
        let mut tsv = String::from("model\tbottom\ttop\talpha\tdelta_e_itp\n");
        for r in &self.consistency {
            writeln!(
                tsv,
                "{}\t{}\t{}\t{}\t{:e}",
                r.model.name(),
                r.bottom,
                r.top,
                r.alpha,
                r.delta_e
            )
            .unwrap();
        }
        tsv
    }

    fn precision_tsv(&self) -> String {
        let mut tsv = String::from(
            "candidate\tcolor\tcd_m2\tf64_r\tf64_g\tf64_b\tfp16_r\tfp16_g\tfp16_b\tmax_codes\t\
             max_quantized_codes\tdelta_e_itp\tfails\n",
        );
        for r in &self.precision {
            writeln!(
                tsv,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:e}\t{}",
                r.scene.name(),
                r.color,
                r.nits,
                r.exact[0],
                r.exact[1],
                r.exact[2],
                r.held[0],
                r.held[1],
                r.held[2],
                r.codes,
                r.quantized,
                r.delta_e,
                r.fails()
            )
            .unwrap();
        }
        tsv
    }

    fn hue_tsv(&self) -> String {
        let mut tsv = String::from(
            "highlight\tcd_m2\toverlay\talpha\tkokewm_deg\tkwin_deg\tlinear_deg\tbest_abs_deg\t\
             best_model\tkokewm_passes\tv1_v3_variant_deg\tv1_v3_variant_passes\n",
        );
        for c in &self.hue {
            writeln!(
                tsv,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                c.highlight,
                c.nits,
                c.overlay,
                c.alpha,
                c.shift(Model::RefWhiteExtended),
                c.shift(Model::PeakRelative),
                c.shift(Model::LinearLight),
                c.best(),
                c.best_model().short_name(),
                c.meets_rule(Model::RefWhiteExtended),
                c.shift(Model::Bt2020RefWhiteExtended),
                c.meets_rule(Model::Bt2020RefWhiteExtended)
            )
            .unwrap();
        }
        tsv
    }
}

/// G-B1–G-B3 of one candidate: a model and the FP16 scene it holds its composites in.
struct CandidateSummary {
    scene: Fp16Scene,
    worst_consistency: ConsistencyRow,
    worst_codes: PrecisionRow,
    worst_quantized: PrecisionRow,
    precision_failures: usize,
    /// Failing stimuli whose most-moved channel is black in BT.2020.
    precision_failures_in_black: usize,
    /// The largest ΔE_ITP of a failing stimulus.
    precision_failure_delta_e: f64,
    precision_count: usize,
    hue_max: f64,
    hue_mean: f64,
    /// Cases over 2° and over the best model + 0.5°.
    hue_failures: usize,
    non_monotone: Vec<String>,
}

impl CandidateSummary {
    fn meets_g_b1(&self) -> bool {
        self.worst_consistency.delta_e <= G_B1_MAX_DELTA_E
    }

    fn meets_g_b2(&self) -> bool {
        self.precision_failures == 0
    }

    fn meets_g_b3_angle(&self) -> bool {
        self.hue_failures == 0
    }

    fn meets_g_b3_monotone(&self) -> bool {
        self.non_monotone.is_empty()
    }

    fn meets_rule(&self) -> bool {
        self.meets_g_b1()
            && self.meets_g_b2()
            && self.meets_g_b3_angle()
            && self.meets_g_b3_monotone()
    }
}

/// A measured fact of kokeWM's model: guarded (it must stay within its limit) or recorded.
struct Fact {
    name: &'static str,
    today: String,
    /// The limit and whether today's value is within it; `None` for a recorded fact.
    guard: Option<(String, bool)>,
}

impl Fact {
    fn guarded(name: &'static str, today: String, limit: String, holds: bool) -> Self {
        Self {
            name,
            today,
            guard: Some((limit, holds)),
        }
    }

    fn recorded(name: &'static str, today: String) -> Self {
        Self {
            name,
            today,
            guard: None,
        }
    }
}

/// Codes for a table cell.
fn codes(code: [f64; 3]) -> String {
    format!("[{:.3}, {:.3}, {:.3}]", code[0], code[1], code[2])
}

/// `target/m1b-c2/` of the workspace.
fn report_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/m1b-c2")
}

#[test]
fn fp16_keeps_its_values_and_rounds_to_nearest_even() {
    for exact in [0.0, 1.0, 0.5, -2.0, 65504.0, 2f64.powi(-14), 2f64.powi(-24)] {
        assert_eq!(fp16(exact), exact);
    }
    // FP16 has 10 fraction bits: 1 + 2^-11 lies halfway between 1 and 1 + 2^-10.
    assert_eq!(fp16(1.0 + 2f64.powi(-11)), 1.0);
    assert_eq!(fp16(1.0 + 3.0 * 2f64.powi(-11)), 1.0 + 2f64.powi(-9));
    assert_eq!(fp16(1.0 + 1.1 * 2f64.powi(-11)), 1.0 + 2f64.powi(-10));
    assert_eq!(fp16(2049.0), 2048.0);
    assert_eq!(fp16(2051.0), 2052.0);
    assert_eq!(fp16(-2051.0), -2052.0);
    assert_eq!(fp16(0.1), 0.0999755859375);
    // Subnormals are spaced 2^-24.
    assert_eq!(fp16(2f64.powi(-25)), 0.0);
    assert_eq!(fp16(3.0 * 2f64.powi(-25)), 2f64.powi(-23));
    assert_eq!(fp16(1e-5), 168.0 * 2f64.powi(-24));
    // The largest finite FP16 is 65504; halfway to the next (65520) overflows.
    assert_eq!(fp16(65519.0), 65504.0);
    assert_eq!(fp16(65520.0), f64::INFINITY);
    assert_eq!(fp16(-1e6), f64::NEG_INFINITY);
}

#[test]
fn held_codes_without_rounding_are_what_each_model_shows() {
    // Every G-B2 stimulus and a few mixed colors: each scene's own copy of its model's
    // blend space must show what koke-color's model shows.
    let mut lights = vec![[0.0; 3], [203.0; 3], [5.0, 0.2, 700.0], [9000.0; 3]];
    for (_, unit) in PRECISION_COLORS {
        lights.extend(precision_levels().into_iter().map(|n| unit.map(|v| v * n)));
    }
    for scene in Fp16Scene::ALL {
        for &light in &lights {
            let shown = scene.model().on_hdr_output(light, light, 0.0);
            let expected = shown.map(|v| {
                TransferFunction::Pq.encode(v / TransferFunction::PQ_PEAK.get()) * CODE_MAX
            });
            let held = scene.held_code(light, |v| v);
            // PQ's slope at black turns f64 rounding of ~1e-13 cd/m² (a matrix round trip
            // in a zero channel) into ~1e-3 code.
            for c in 0..3 {
                assert!(
                    (held[c] - expected[c]).abs() < 0.01,
                    "{scene:?} {light:?}: {held:?} vs {expected:?}"
                );
            }
        }
    }
}

/// A G-B3 case over a red highlight with the hue changes of kokeWM, KWin and linear.
fn hue_case(alpha: f64, shifts: [f64; 3]) -> HueCase {
    HueCase {
        highlight: "BT.2020 red",
        nits: 1000.0,
        overlay: "white",
        alpha,
        shifts,
        variant_shift: 0.0,
    }
}

#[test]
fn g_b3_rule_allows_2_degrees_or_half_a_degree_over_the_best_model() {
    let meets = |kokewm: f64, others: [f64; 2]| {
        hue_case(0.5, [kokewm, others[0], others[1]]).meets_rule(Model::RefWhiteExtended)
    };
    // At most 2°, whatever the others do; the sign does not count.
    assert!(meets(2.0, [0.1, 0.1]));
    assert!(meets(-2.0, [0.1, -0.1]));
    // Over 2°: at most 0.5° more than the best |Δh|, whose sign does not count either.
    assert!(!meets(2.6, [2.0, 9.0]));
    assert!(meets(2.5, [2.0, 9.0]));
    assert!(meets(3.0, [-2.6, 9.0]));
    assert!(!meets(-3.0, [2.4, -9.0]));
    // kokeWM's own change is one of the models': the best model always passes.
    assert!(meets(-15.0, [20.0, -18.0]));
    let case = hue_case(0.5, [3.0, -2.6, 9.0]);
    assert_eq!(case.best(), 2.6);
    assert_eq!(case.best_model(), Model::PeakRelative);
}

/// A G-B2 stimulus of `scene` that FP16 moves by `codes` before quantization and by
/// `quantized` after, in a channel that is black in BT.2020.
fn precision_row(scene: Fp16Scene, codes: f64, quantized: f64) -> PrecisionRow {
    PrecisionRow {
        scene,
        color: "BT.2020 green",
        nits: 1000.0,
        exact: [0.0, 700.0, 0.0],
        held: [codes, 700.0, 0.0],
        codes,
        quantized,
        delta_e: 0.0,
    }
}

#[test]
fn g_b2_allows_half_a_code_before_quantization_and_one_after() {
    let fails = |codes, quantized| precision_row(Fp16Scene::KokeWm, codes, quantized).fails();
    assert!(!fails(0.0, 0.0));
    assert!(!fails(0.5, 1.0));
    assert!(fails(0.51, 1.0));
    assert!(fails(0.4, 2.0));
}

/// A comparison in which kokeWM meets every gate, each at its limit: one G-B1 composite,
/// one G-B2 stimulus and one overlay's G-B3 sequence over [`ALPHAS`], in which KWin and
/// linear change the hue more.
fn passing_comparison() -> Comparison {
    Comparison {
        consistency: vec![ConsistencyRow {
            model: Model::RefWhiteExtended,
            bottom: "red",
            top: "white",
            alpha: 0.5,
            delta_e: G_B1_MAX_DELTA_E,
        }],
        precision: vec![precision_row(
            Fp16Scene::KokeWm,
            G_B2_MAX_CODES,
            G_B2_MAX_QUANTIZED_CODES,
        )],
        hue: vec![
            hue_case(0.25, [-0.5, -3.0, -4.0]),
            hue_case(0.5, [-1.0, -6.0, -8.0]),
            hue_case(0.75, [-2.0, -9.0, -12.0]),
        ],
        look_change: Vec::new(),
        sdr_precision: Vec::new(),
    }
}

#[test]
fn the_verdict_names_each_gate_kokewm_misses() {
    assert_eq!(
        passing_comparison().failures(Fp16Scene::KokeWm),
        Vec::<String>::new()
    );
    let only_failure = |comparison: Comparison| {
        let failures = comparison.failures(Fp16Scene::KokeWm);
        assert_eq!(failures.len(), 1, "{failures:?}");
        failures[0].clone()
    };

    let mut c = passing_comparison();
    c.consistency[0].delta_e = 2.0 * G_B1_MAX_DELTA_E;
    assert!(only_failure(c).starts_with("G-B1:"));

    for (codes, quantized) in [(0.51, 1.0), (0.4, 2.0)] {
        let mut c = passing_comparison();
        c.precision[0] = precision_row(Fp16Scene::KokeWm, codes, quantized);
        let failure = only_failure(c);
        assert!(
            failure.starts_with("G-B2:") && failure.contains("1 of 1 stimuli"),
            "{failure}"
        );
    }

    // 2.6° against KWin's 2.0°, still monotone.
    let mut c = passing_comparison();
    c.hue[2].shifts = [-2.6, -2.0, -12.0];
    let failure = only_failure(c);
    assert!(
        failure.starts_with("G-B3:") && failure.contains("1 of 3 cases"),
        "{failure}"
    );

    // Within 2° throughout, but back and forth.
    let mut c = passing_comparison();
    c.hue[1].shifts = [0.5, -6.0, -8.0];
    let failure = only_failure(c);
    assert!(
        failure.starts_with("G-B3:") && failure.contains("not monotone"),
        "{failure}"
    );
}

/// An overlay's G-B3 sequence over [`ALPHAS`] that is not monotone in kokeWM's model (white
/// over red 1000 cd/m², as measured), and is in KWin's and linear's.
fn non_monotone_sequence() -> [HueCase; 3] {
    [
        hue_case(0.25, [1.39, -5.02, -13.81]),
        hue_case(0.5, [-6.31, -16.12, -20.64]),
        hue_case(0.75, [-26.66, -24.26, -25.08]),
    ]
}

/// The decision's state in small: kokeWM fails the frozen rule as it did on 2026-10-02 (G-B2
/// on a BT.2020 primary, G-B3 over the rule and non-monotone), and every guarded fact sits at
/// its limit. Its precision rows: [0] BT.2020 green at the code limits, [1] BT.2020 green far
/// over them, [2] a neutral at the code limits, [3] another candidate's neutral that would
/// break both G-B2 guards (the guard judges kokeWM's scene only).
fn guarded_comparison() -> Comparison {
    let mut c = passing_comparison();
    let mut primary = precision_row(Fp16Scene::KokeWm, 156.0, 156.0);
    primary.delta_e = GUARD_G_B2_MAX_DELTA_E;
    let neutral = PrecisionRow {
        scene: Fp16Scene::KokeWm,
        color: "neutral",
        nits: 1000.0,
        exact: [700.0; 3],
        held: [700.0 + G_B2_MAX_CODES; 3],
        codes: G_B2_MAX_CODES,
        quantized: G_B2_MAX_QUANTIZED_CODES,
        delta_e: 0.1,
    };
    let other_scene = PrecisionRow {
        scene: Fp16Scene::LinearBt709,
        held: [702.0; 3],
        codes: 2.0,
        quantized: 2.0,
        delta_e: 1.0,
        ..neutral.clone()
    };
    c.precision.extend([primary, neutral, other_scene]);
    for _ in 0..GUARD_G_B3_MAX_NON_MONOTONE {
        c.hue.extend(non_monotone_sequence());
    }
    c
}

#[test]
fn the_guard_accepts_the_decisions_state_and_names_each_fact_that_gets_worse() {
    let c = guarded_comparison();
    let failures = c.failures(Fp16Scene::KokeWm);
    assert!(
        failures.iter().any(|f| f.starts_with("G-B2:"))
            && failures.iter().any(|f| f.contains("not monotone")),
        "{failures:?}"
    );
    assert_eq!(c.regressions(), Vec::<String>::new());
    let only_regression = |comparison: Comparison| {
        let regressions = comparison.regressions();
        assert_eq!(regressions.len(), 1, "{regressions:?}");
        regressions[0].clone()
    };

    let mut c = guarded_comparison();
    c.consistency[0].delta_e = 2.0 * G_B1_MAX_DELTA_E;
    let regression = only_regression(c);
    assert!(regression.starts_with("G-B1"), "{regression}");

    // A stimulus over the code limits is accepted; any stimulus seen worse is not, over the
    // code limits ([1]) or within them ([2]).
    for row in [1, 2] {
        let mut c = guarded_comparison();
        c.precision[row].delta_e = 0.21;
        let regression = only_regression(c);
        assert!(
            regression.starts_with("G-B2") && regression.contains("ΔE_ITP"),
            "{regression}"
        );
    }

    for (codes, quantized) in [(0.51, 1.0), (0.4, 2.0)] {
        let mut c = guarded_comparison();
        (c.precision[2].codes, c.precision[2].quantized) = (codes, quantized);
        let regression = only_regression(c);
        assert!(
            regression.starts_with("G-B2") && regression.contains("neutral"),
            "{regression}"
        );
    }

    // A guard over no neutral stimulus guards nothing (a renamed label).
    let mut c = guarded_comparison();
    c.precision[2].color = "gray";
    let regression = only_regression(c);
    assert!(
        regression.starts_with("G-B2") && regression.contains("neutral"),
        "{regression}"
    );

    let mut c = guarded_comparison();
    c.hue.extend(non_monotone_sequence());
    let regression = only_regression(c);
    assert!(
        regression.starts_with("G-B3") && regression.contains("9 / 10"),
        "{regression}"
    );
}

#[test]
fn the_report_records_the_decision_and_the_guard() {
    let md = Comparison::compute().markdown();
    for expected in [
        "fails the rule frozen in P0",
        "Decision (user, 2026-10-02)",
        "## Regression guard (kokeWM)",
    ] {
        assert!(md.contains(expected), "missing {expected:?}");
    }
    assert!(!md.contains("stops before G2"));
}

#[test]
fn g_b2_linear_light_fails_only_in_a_bt709_scene() {
    let comparison = Comparison::compute();
    let bt709 = comparison.summary(Fp16Scene::LinearBt709);
    let bt2020 = comparison.summary(Fp16Scene::LinearBt2020);
    // Linear blending is the same light in any primaries; a BT.709 FP16 scene rounds the
    // zero channels of BT.2020's primaries away from black, a BT.2020 one keeps them.
    assert!(!bt709.meets_g_b2());
    assert_eq!(bt709.precision_failures, bt709.precision_failures_in_black);
    assert!(bt2020.meets_g_b2(), "{:?}", bt2020.worst_codes);
    assert_eq!(
        bt709.worst_consistency.delta_e,
        bt2020.worst_consistency.delta_e
    );
    assert_eq!(bt709.hue_failures, bt2020.hue_failures);
}

#[test]
fn every_model_shows_opaque_content_as_it_is() {
    let content = [sdr_light([0.2, 0.5, 0.9]), sdr_light([1.0, 0.0, 0.3])];
    for model in Model::ALL {
        for top in content {
            for shown in [
                model.on_sdr_output(content[0], top, 1.0),
                model.on_hdr_output(content[0], top, 1.0),
            ] {
                assert!(
                    delta_e(shown, top) < 1e-9,
                    "{model:?}: {shown:?} vs {top:?}"
                );
            }
        }
    }
}

#[test]
fn g_b1_is_zero_for_kokewm_and_linear_light_and_only_chromatic_for_kwin() {
    let rows = sdr_consistency();
    assert_eq!(
        rows.len(),
        Model::ALL.len() * SDR_COLORS.len() * SDR_COLORS.len() * ALPHAS.len()
    );
    let neutral = |name: &str| {
        SDR_COLORS
            .iter()
            .any(|&(n, [r, g, b])| n == name && r == g && g == b)
    };
    for row in &rows {
        match row.model {
            Model::RefWhiteExtended | Model::LinearLight => {
                assert!(row.delta_e <= G_B1_MAX_DELTA_E, "{row:?}")
            }
            Model::PeakRelative | Model::Bt2020RefWhiteExtended
                if neutral(row.bottom) && neutral(row.top) =>
            {
                assert!(row.delta_e <= G_B1_MAX_DELTA_E, "{row:?}")
            }
            Model::PeakRelative | Model::Bt2020RefWhiteExtended => {}
        }
    }
    // KWin blends in the output's primaries, so chromatic pairs differ between the outputs.
    assert!(
        rows.iter()
            .any(|r| r.model == Model::PeakRelative && r.delta_e > 0.1),
        "PeakRelative is output-independent?"
    );
}

#[test]
fn g_b2_neutrals_survive_fp16_in_every_scene_and_bt2020_scenes_keep_black_channels() {
    let rows = fp16_precision();
    let levels = precision_levels();
    assert_eq!(levels.first(), Some(&0.005));
    assert_eq!(levels.last(), Some(&10000.0));
    assert_eq!(
        rows.len(),
        Fp16Scene::ALL.len() * PRECISION_COLORS.len() * levels.len()
    );
    for row in &rows {
        if row.color == "neutral" {
            assert!(row.codes <= G_B2_MAX_CODES, "{row:?}");
        }
        // A scene with BT.2020's primaries holds their zero channels exactly.
        if matches!(
            row.scene,
            Fp16Scene::KWin | Fp16Scene::LinearBt2020 | Fp16Scene::V1Bt2020
        ) {
            for c in 0..3 {
                if row.exact[c] < 0.01 {
                    assert_eq!(row.held[c], row.exact[c], "{row:?}");
                }
            }
        }
    }
}

#[test]
fn g_b3_a_black_overlay_only_darkens_and_gamma_models_darken_alike() {
    let cases = highlight_hue();
    assert_eq!(
        cases.len(),
        HIGHLIGHTS.len() * HIGHLIGHT_NITS.len() * OVERLAYS.len() * ALPHAS.len()
    );
    let black = sdr_light([0.0; 3]);
    for (highlight, unit) in HIGHLIGHTS {
        for nits in HIGHLIGHT_NITS {
            let bottom = unit.map(|v| v * nits);
            for model in Model::ALL {
                let intensity =
                    |alpha| Ictcp::from_bt2020_nits(model.on_hdr_output(bottom, black, alpha)).i;
                let sequence: Vec<f64> = [0.0, 0.25, 0.5, 0.75].map(intensity).to_vec();
                assert!(
                    sequence.windows(2).all(|w| w[1] < w[0]),
                    "{model:?} {highlight} {nits}: {sequence:?}"
                );
            }
            if nits >= PEAK {
                continue;
            }
            // Below the peak nothing clamps, and source-over with black scales every channel
            // of a gamma 2.2 model by the same (1 - α)^2.2.
            for alpha in ALPHAS {
                let darkened = bottom.map(|v| v * (1.0 - alpha).powf(2.2));
                for model in [
                    Model::RefWhiteExtended,
                    Model::PeakRelative,
                    Model::Bt2020RefWhiteExtended,
                ] {
                    let shown = model.on_hdr_output(bottom, black, alpha);
                    for c in 0..3 {
                        assert!(
                            (shown[c] - darkened[c]).abs() <= 1e-9 * darkened[c].max(1.0),
                            "{model:?} {highlight} {nits} α {alpha}: {shown:?} vs {darkened:?}"
                        );
                    }
                }
            }
        }
    }
    for case in cases
        .iter()
        .filter(|c| c.overlay == "black" && c.nits < PEAK)
    {
        let kokewm = case.shift(Model::RefWhiteExtended);
        let kwin = case.shift(Model::PeakRelative);
        assert!((kokewm - kwin).abs() < 1e-6, "{case:?}");
    }
}

#[test]
fn variant_v1_shows_kwins_light_on_hdr_below_the_peak() {
    // Gamma 2.2 blending is scale-invariant and both blend in BT.2020, so 1.0 = reference
    // white (V1) or = peak (KWin) only differs where KWin clamps. KWin's BT.2020 → BT.2020
    // matrix is the identity only to ~1e-16, which gamma 2.2's slope at 0 turns into ~1e-7
    // of the light in a highlight's zero channels.
    let overlays = OVERLAYS.map(|(_, code)| sdr_light(code));
    for (_, unit) in HIGHLIGHTS {
        let bottom = unit.map(|v| v * 1000.0);
        for top in overlays {
            for alpha in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let v1 = Model::Bt2020RefWhiteExtended.on_hdr_output(bottom, top, alpha);
                let kwin = Model::PeakRelative.on_hdr_output(bottom, top, alpha);
                for c in 0..3 {
                    assert!(
                        (v1[c] - kwin[c]).abs() <= 1e-6 * kwin[c].abs().max(1.0),
                        "α {alpha}: {v1:?} vs {kwin:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn sdr_held_codes_without_rounding_are_the_content() {
    // A BT.709 → BT.2020 → BT.709 round trip in f64 leaves ~1e-17 in a zero channel, which
    // gamma 2.2's slope at 0 turns into ~1e-6 code.
    for scene in Fp16Scene::ALL {
        for (stimulus, code) in sdr_precision_stimuli() {
            let shown = scene.sdr_held_code(sdr_light(code), |v| v);
            for c in 0..3 {
                assert!(
                    (shown[c] - code[c] * SDR_CODE_MAX).abs() < 1e-4,
                    "{scene:?} {stimulus}: {shown:?} vs {code:?}"
                );
            }
        }
    }
}

#[test]
fn monotone_sequences() {
    assert!(monotone(&[0.0, 1.0, 1.0, 3.0]));
    assert!(monotone(&[0.0, -1.0, -2.0]));
    assert!(!monotone(&[0.0, 1.0, -2.0]));
    assert!(!monotone(&[0.0, -1.2, 1.6, -15.9]));
}

/// G-B1–G-B3 for the plan's three models and the variants: writes
/// `target/m1b-c2/blend_space_report.md` and its TSV tables, the record of the frozen rule
/// (which kokeWM's model and every other candidate fail), then asserts the regression guard
/// on kokeWM's model that replaced the rule (the module documentation).
#[test]
fn blend_space_report() {
    let comparison = Comparison::compute();
    let dir = report_dir();
    fs::create_dir_all(&dir).unwrap();
    for (name, content) in comparison.files() {
        fs::write(dir.join(name), content).unwrap();
    }
    let regressions = comparison.regressions();
    let mut message = String::new();
    for regression in &regressions {
        writeln!(message, "  - {regression}").unwrap();
    }
    assert!(
        regressions.is_empty(),
        "kokeWM's blend space (ADR-004) got worse than when the user kept it on 2026-10-02. \
         Tables: {}\n{message}",
        dir.display()
    );
}
