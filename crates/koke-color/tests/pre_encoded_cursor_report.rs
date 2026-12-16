// SPDX-License-Identifier: GPL-3.0-or-later
//! M1b C2 (m1b-plan 6.3): the pre-encoded cursor experiment, offline. The composited cursor
//! (blended in the blend space, then PQ encoded) is compared with the cursor-plane
//! approximation (the cursor pre-encoded to PQ / BT.2020 in ARGB8888, blended by the display
//! engine in PQ code space over the 10-bit scanout). `pre_encoded_cursor_report` writes the
//! table to `target/m1b-c2/` with the verdict on the thresholds frozen in P0 (chapter 12,
//! decision 4). The verdict goes into ADR-009; it gates nothing (the cursor plane is M5
//! either way), so the test records it instead of asserting it.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use koke_color::metrics::{Ictcp, delta_e_itp};
use koke_color::{DisplayLuminance, EncodePlan, Nits, OutputColor, TransferFunction, alpha};

/// ΔE_ITP an opaque cursor pixel may be off by.
const OPAQUE_MAX_DELTA_E: f64 = 1.0;
/// ΔE_ITP an anti-aliased edge pixel may be off by.
const EDGE_MAX_DELTA_E: f64 = 3.0;

/// The default reference white (m1b-plan 3): the cursor's white.
const REFERENCE_WHITE: f64 = 203.0;
/// The largest 10-bit code (the scanout) and 8-bit code (the cursor buffer).
const CODE10: f64 = 1023.0;
const CODE8: f64 = 255.0;

/// The backgrounds, as blend-space values (BT.709, gamma 2.2, 1.0 = reference white).
fn backgrounds() -> [(&'static str, [f64; 3]); 4] {
    let hdr_white = (1000.0 / REFERENCE_WHITE).powf(1.0 / 2.2);
    [
        ("black", [0.0; 3]),
        ("SDR gray 50 %", [0.5; 3]),
        ("SDR white", [1.0; 3]),
        ("HDR white 1000 cd/m²", [hdr_white; 3]),
    ]
}

/// A pixel of the black-and-white arrow: premultiplied ARGB8888 with equal color channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CursorPixel {
    alpha: u8,
    /// The premultiplied gray level, at most `alpha`.
    gray: u8,
}

impl CursorPixel {
    fn is_opaque(self) -> bool {
        self.alpha == u8::MAX
    }

    fn describe(self) -> String {
        format!("a={} c={}", self.alpha, self.gray)
    }
}

/// The arrow's pixels: the opaque fill, outline and the grays between them, and the
/// anti-aliased outer edge in black, white and gray.
fn cursor_pixels() -> Vec<CursorPixel> {
    let mut pixels: Vec<CursorPixel> = [255, 0, 64, 128, 192]
        .map(|gray| CursorPixel { alpha: 255, gray })
        .to_vec();
    for alpha in [32, 64, 128, 192, 224] {
        for gray in [0, alpha, alpha / 2] {
            pixels.push(CursorPixel { alpha, gray });
        }
    }
    pixels
}

fn hdr10() -> EncodePlan {
    let nits = |v| Nits::new(v).unwrap();
    OutputColor::Hdr10 {
        reference_white: nits(REFERENCE_WHITE),
        display: DisplayLuminance {
            peak: nits(1107.1),
            max_frame_average: nits(972.2),
            min: nits(0.1064),
        },
    }
    .encode_plan()
}

/// A code value rounded to the nearest 10-bit code.
fn quantize10(code: f64) -> f64 {
    (code * CODE10).round() / CODE10
}

/// The light (linear BT.2020 in cd/m²) of PQ code values.
fn pq_light(code: [f64; 3]) -> [f64; 3] {
    code.map(|v| TransferFunction::Pq.decode(v) * TransferFunction::PQ_PEAK.get())
}

/// The light the 10-bit output shows for the cursor composited in the blend space: the
/// premultiplied pixel over `background` (source-over), PQ encoded, rounded to 10 bits.
fn composited(pixel: CursorPixel, background: [f64; 3]) -> [f64; 3] {
    let alpha = f64::from(pixel.alpha) / CODE8;
    let gray = f64::from(pixel.gray) / CODE8;
    let blend = background.map(|b| gray + b * (1.0 - alpha));
    pq_light(hdr10().apply(blend).map(quantize10))
}

/// The light the output shows for the cursor plane: the pixel pre-encoded to PQ (SDR white
/// at the reference white) and premultiplied into ARGB8888, blended by the display engine
/// in code space over the 10-bit scanout of `background`, rounded to 10 bits.
fn pre_encoded(pixel: CursorPixel, background: [f64; 3]) -> [f64; 3] {
    let plan = hdr10();
    let gray = f64::from(pixel.gray) / CODE8;
    let premultiplied = [gray, gray, gray, f64::from(pixel.alpha) / CODE8];
    let cursor =
        alpha::convert(premultiplied, |rgb| plan.apply(rgb)).map(|v| (v * CODE8).round() / CODE8);
    let scanout = plan.apply(background).map(quantize10);
    pq_light(std::array::from_fn(|c| {
        quantize10(cursor[c] + scanout[c] * (1.0 - cursor[3]))
    }))
}

/// One pixel over one background.
#[derive(Debug, Clone)]
struct CursorRow {
    background: &'static str,
    pixel: CursorPixel,
    composited: [f64; 3],
    pre_encoded: [f64; 3],
    delta_e: f64,
}

impl CursorRow {
    fn limit(&self) -> f64 {
        if self.pixel.is_opaque() {
            OPAQUE_MAX_DELTA_E
        } else {
            EDGE_MAX_DELTA_E
        }
    }

    fn passes(&self) -> bool {
        self.delta_e <= self.limit()
    }
}

fn cursor_rows() -> Vec<CursorRow> {
    let mut rows = Vec::new();
    for (background_name, background) in backgrounds() {
        for pixel in cursor_pixels() {
            let composited = composited(pixel, background);
            let pre_encoded = pre_encoded(pixel, background);
            rows.push(CursorRow {
                background: background_name,
                pixel,
                composited,
                pre_encoded,
                delta_e: delta_e_itp(
                    &Ictcp::from_bt2020_nits(composited),
                    &Ictcp::from_bt2020_nits(pre_encoded),
                ),
            });
        }
    }
    rows
}

/// The 10-bit code of a neutral light (its first channel).
fn code10(light: [f64; 3]) -> f64 {
    TransferFunction::Pq.encode(light[0] / TransferFunction::PQ_PEAK.get()) * CODE10
}

/// The report (Markdown) and its table (TSV), by file name.
fn report_files(rows: &[CursorRow]) -> Vec<(&'static str, String)> {
    let worst = |opaque: bool, background: Option<&str>| {
        rows.iter()
            .filter(|r| r.pixel.is_opaque() == opaque)
            .filter(|r| background.is_none_or(|b| r.background == b))
            .map(|r| r.delta_e)
            .fold(0.0, f64::max)
    };
    let passes = rows.iter().all(CursorRow::passes);
    let mut md = String::new();
    let w = &mut md;
    writeln!(
        w,
        "# M1b C2: pre-encoded cursor experiment (m1b-plan 6.3)\n"
    )
    .unwrap();
    writeln!(
        w,
        "Generated by `cargo test -p koke-color --test pre_encoded_cursor_report` \
         (deterministic). Thresholds frozen in P0 (chapter 12, decision 4).\n"
    )
    .unwrap();
    writeln!(w, "## Verdict\n").unwrap();
    writeln!(
        w,
        "The pre-encoded cursor **{}**: opaque pixels max ΔE_ITP {:.3} (limit \
         {OPAQUE_MAX_DELTA_E}), anti-aliased edges max ΔE_ITP {:.3} (limit {EDGE_MAX_DELTA_E}). \
         For ADR-009; it gates nothing (the cursor plane path is M5 either way).",
        if passes { "passes" } else { "FAILS" },
        worst(true, None),
        worst(false, None)
    )
    .unwrap();
    writeln!(w, "\n## Setup\n").unwrap();
    writeln!(
        w,
        "- HDR10 output (BT.2020, PQ, 10-bit scanout), reference white {REFERENCE_WHITE} \
         cd/m² (the cursor's white).\n\
         - Cursor: a black-and-white arrow in premultiplied ARGB8888 (`a` = alpha, `c` = the \
         premultiplied gray, both 0–255).\n\
         - Composited (kokeWM's default): source-over in the blend space (`c/255 + bg·(1 − \
         a/255)`), the output's `EncodePlan`, rounded to 10 bits.\n\
         - Pre-encoded (cursor plane): unpremultiply, the same `EncodePlan` (PQ, BT.2020, SDR \
         white at the reference white), premultiply, round to 8 bits; the display engine \
         blends `cursor + scanout·(1 − a/255)` in code space over the 10-bit scanout code; the \
         result is rounded to 10 bits.\n\
         - ΔE_ITP (ITU-R BT.2124) between the light of the two results. Opaque pixels (a = \
         255) must stay within {OPAQUE_MAX_DELTA_E}, edge pixels (a < 255) within \
         {EDGE_MAX_DELTA_E}."
    )
    .unwrap();
    writeln!(w, "\n## Per background\n").unwrap();
    writeln!(w, "| background | max ΔE_ITP opaque | max ΔE_ITP edge |").unwrap();
    writeln!(w, "|---|---|---|").unwrap();
    for (background, _) in backgrounds() {
        writeln!(
            w,
            "| {background} | {:.3} | {:.3} |",
            worst(true, Some(background)),
            worst(false, Some(background))
        )
        .unwrap();
    }
    writeln!(w, "\n## Every pixel\n").unwrap();
    writeln!(
        w,
        "| background | pixel | kind | composited code | pre-encoded code | ΔE_ITP | limit | \
         passes |"
    )
    .unwrap();
    writeln!(w, "|---|---|---|---|---|---|---|---|").unwrap();
    let mut tsv = String::from(
        "background\talpha\tgray\tkind\tcomposited_code\tpre_encoded_code\tdelta_e_itp\tlimit\t\
         passes\n",
    );
    for r in rows {
        let kind = if r.pixel.is_opaque() {
            "opaque"
        } else {
            "edge"
        };
        writeln!(
            w,
            "| {} | {} | {kind} | {:.0} | {:.0} | {:.3} | {} | {} |",
            r.background,
            r.pixel.describe(),
            code10(r.composited),
            code10(r.pre_encoded),
            r.delta_e,
            r.limit(),
            if r.passes() { "yes" } else { "**no**" }
        )
        .unwrap();
        writeln!(
            tsv,
            "{}\t{}\t{}\t{kind}\t{}\t{}\t{}\t{}\t{}",
            r.background,
            r.pixel.alpha,
            r.pixel.gray,
            code10(r.composited),
            code10(r.pre_encoded),
            r.delta_e,
            r.limit(),
            r.passes()
        )
        .unwrap();
    }
    vec![
        ("pre_encoded_cursor_report.md", md),
        ("pre_encoded_cursor.tsv", tsv),
    ]
}

/// `target/m1b-c2/` of the workspace.
fn report_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/m1b-c2")
}

#[test]
fn a_transparent_pixel_leaves_the_background_in_both_paths() {
    let transparent = CursorPixel { alpha: 0, gray: 0 };
    for (name, background) in backgrounds() {
        let shown = pq_light(hdr10().apply(background).map(quantize10));
        assert_eq!(composited(transparent, background), shown, "{name}");
        assert_eq!(pre_encoded(transparent, background), shown, "{name}");
    }
}

#[test]
fn opaque_black_and_white_cover_the_background_in_both_paths() {
    let white_code = quantize10(hdr10().apply([1.0; 3])[0]);
    for (name, background) in backgrounds() {
        let black = CursorPixel {
            alpha: 255,
            gray: 0,
        };
        assert_eq!(composited(black, background), [0.0; 3], "{name}");
        assert_eq!(pre_encoded(black, background), [0.0; 3], "{name}");
        let white = CursorPixel {
            alpha: 255,
            gray: 255,
        };
        assert_eq!(
            composited(white, background),
            pq_light([white_code; 3]),
            "{name}"
        );
        // The 8-bit cursor code of white (148.05 → 148) lands on the same 10-bit code (594).
        assert_eq!(
            pre_encoded(white, background),
            composited(white, background),
            "{name}"
        );
    }
}

#[test]
fn the_pre_encoded_cursor_blends_in_code_space() {
    // Half-covered white over the HDR white: the plane mixes the codes, not the light.
    let pixel = CursorPixel {
        alpha: 128,
        gray: 128,
    };
    let hdr_white = backgrounds()[3].1;
    let plan = hdr10();
    let cursor_code = (plan.apply([1.0; 3])[0] * 128.0).round() / CODE8;
    let background_code = quantize10(plan.apply(hdr_white)[0]);
    let mixed = quantize10(cursor_code + background_code * (1.0 - 128.0 / CODE8));
    assert_eq!(pre_encoded(pixel, hdr_white), pq_light([mixed; 3]));
}

#[test]
fn the_arrow_has_opaque_and_edge_pixels() {
    let pixels = cursor_pixels();
    assert_eq!(pixels.iter().filter(|p| p.is_opaque()).count(), 5);
    assert_eq!(pixels.len(), 5 + 5 * 3);
    assert!(pixels.iter().all(|p| p.gray <= p.alpha));
}

/// The experiment of m1b-plan 6.3: writes `target/m1b-c2/pre_encoded_cursor_report.md` and
/// its TSV table, and prints the verdict.
#[test]
fn pre_encoded_cursor_report() {
    let rows = cursor_rows();
    assert_eq!(rows.len(), backgrounds().len() * cursor_pixels().len());
    assert!(rows.iter().all(|r| r.delta_e.is_finite()));
    let dir = report_dir();
    fs::create_dir_all(&dir).unwrap();
    for (name, content) in report_files(&rows) {
        fs::write(dir.join(name), content).unwrap();
    }
    let failing: Vec<String> = rows
        .iter()
        .filter(|r| !r.passes())
        .map(|r| {
            format!(
                "{} over {}: ΔE_ITP {:.3} > {}",
                r.pixel.describe(),
                r.background,
                r.delta_e,
                r.limit()
            )
        })
        .collect();
    let mut summary = String::new();
    writeln!(
        summary,
        "pre-encoded cursor: {} (tables in {})",
        if failing.is_empty() { "PASS" } else { "FAIL" },
        dir.display()
    )
    .unwrap();
    for line in &failing {
        writeln!(summary, "  {line}").unwrap();
    }
    println!("{summary}");
}
