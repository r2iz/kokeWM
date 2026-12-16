// SPDX-License-Identifier: GPL-3.0-or-later
//! `--debug-hdr-pattern` (M1b 4.5, S4's `hdr-pattern`): PQ steps from 0.1 to 10000 cd/m²,
//! BT.709 and BT.2020 primaries, SDR gray steps and the blend comparison strip, as opaque
//! and translucent solids whose colors koke-color computes, on black.

use koke_color::blend_models::{LinearLight, PeakRelative};
use koke_color::{
    BlendModel, BlendSpace, DisplayLuminance, EncodePlan, Nits, OutputColor, Primaries,
    TransferFunction, rgb_to_rgb,
};
use koke_geom::{GlobalLogical, Point, Rect, Size};
use smithay::backend::renderer::Color32F;

use crate::elements::scene::{OverlayKey, SceneSolid};

/// The neutral steps, in cd/m²: dense around the display's peak, where S4 asks whether
/// the steps stay apart up to about 1000 cd/m² and merge above.
const PQ_STEPS: [f64; 16] = [
    0.1, 1.0, 5.0, 10.0, 50.0, 100.0, 203.0, 300.0, 500.0, 700.0, 850.0, 1000.0, 1200.0, 1500.0,
    4000.0, 10000.0,
];
/// The SDR gray steps, evenly spaced in blend space from black to white.
const GRAY_STEPS: usize = 16;
/// The coverages of SDR white in the comparison strip (C2's G-B3).
const STRIP_ALPHAS: [f64; 3] = [0.25, 0.5, 0.75];
/// The strip's highlights: BT.2020 red and green.
const HIGHLIGHT_CHANNELS: [usize; 2] = [0, 1];
/// The highlight's luminance on a display that shows it (C2's G-B3), in cd/m².
const HIGHLIGHT: f64 = 1000.0;
/// The share of a cell that its solid covers along a row: the rest is the gap to the next.
const CELL_FILL: f64 = 0.9;

/// The HDR10 output a pattern is made for: the luminance of SDR white (blend-space 1.0) and
/// what the display shows. The KWin column of the strip blends relative to its peak.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct PatternColor {
    pub(crate) reference_white: Nits,
    pub(crate) display: DisplayLuminance,
}

impl PatternColor {
    /// Plan 3's defaults: SDR white at 203 cd/m² on a display of 1000 / 400 / 0.005 cd/m².
    /// The pattern's target where the output has no HDR color to take it from (the nested
    /// mode, and a TTY output whose schedule never asks for HDR).
    pub(crate) fn nominal() -> Self {
        let nits = |v| Nits::new(v).expect("plan 3's defaults are luminances");
        Self {
            reference_white: nits(203.0),
            display: DisplayLuminance {
                peak: nits(1000.0),
                max_frame_average: nits(400.0),
                min: nits(0.005),
            },
        }
    }

    /// The strip's highlight luminance: [`HIGHLIGHT`], or a tenth below the display's
    /// peak when that is lower (plan 4.5: the highlight stays below the peak).
    fn highlight(&self) -> f64 {
        let peak = self.display.peak.get();
        if peak > HIGHLIGHT {
            HIGHLIGHT
        } else {
            0.9 * peak
        }
    }

    /// Display light (linear BT.709 in cd/m²) as an opaque solid's color.
    fn opaque(&self, light: [f64; 3]) -> Color32F {
        let [r, g, b] = BlendSpace::from_display_nits(light, self.reference_white);
        Color32F::new(r as f32, g as f32, b as f32, 1.0)
    }

    /// The PQ encode of this output.
    pub(crate) fn encode_plan(&self) -> EncodePlan {
        OutputColor::Hdr10 {
            reference_white: self.reference_white,
            display: self.display,
        }
        .encode_plan()
    }
}

/// The primaries of a patch.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Gamut {
    Bt709,
    Bt2020,
}

/// A column of the comparison strip: kokeWM's blend drawn for real, or the CPU composite of
/// another model (plan 2.2, G-B4).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum StripModel {
    /// A translucent white solid over the highlight's solid, blended by the GPU.
    KokeWm,
    /// KWin's model (`PeakRelative`, 1.0 = the display's peak).
    KWin,
    /// Linear light.
    Linear,
}

/// What a patch of the pattern shows.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Patch {
    /// Neutral light of `nits` cd/m².
    PqStep { nits: f64 },
    /// SDR gray: blend-space `value` (0 to 1).
    Gray { value: f64 },
    /// A primary (`channel` 0, 1, 2 = red, green, blue) of `gamut` at the light of SDR
    /// white.
    Primary { gamut: Gamut, channel: usize },
    /// A BT.2020 primary at the highlight's luminance, bare.
    Highlight { channel: usize },
    /// SDR white with coverage `alpha` over the BT.2020 highlight `channel`, composited by
    /// `model`. For kokeWM it is the translucent white, which the GPU blends over the
    /// [`Patch::StripHighlight`] behind it.
    Strip {
        model: StripModel,
        channel: usize,
        alpha: f64,
    },
    /// The highlight under kokeWM's translucent white.
    StripHighlight { channel: usize, alpha: f64 },
    /// Opaque black over the pattern's box, behind every other solid: the pattern shows
    /// against black whatever the windows under it show, and a window under it cannot raise
    /// the frame's mean luminance past the brightness gate (M1b T4).
    Backing,
}

/// One solid of the pattern and what it shows.
#[derive(Clone, Debug)]
pub(crate) struct PatternPatch {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the tests check what each solid shows")
    )]
    pub(crate) patch: Patch,
    pub(crate) solid: SceneSolid,
}

/// The HDR pattern laid out on `area` (an output's logical rectangle), front to back. Its
/// solids are opaque except kokeWM's translucent whites, which lie in front of their
/// highlights; no other two overlap, and all lie on the black backing, the last solid.
/// Overlay keys are `first_key` and up.
pub(crate) fn hdr_pattern(
    area: Rect<i32, GlobalLogical>,
    color: &PatternColor,
    first_key: u64,
) -> Vec<PatternPatch> {
    let layout = Layout::of(area);
    let mut cells: Vec<(Patch, Rect<f64, GlobalLogical>, Color32F)> = Vec::new();

    for (step, at) in PQ_STEPS.iter().zip(layout.row(0.0, 0.08, PQ_STEPS.len())) {
        cells.push((Patch::PqStep { nits: *step }, at, color.opaque([*step; 3])));
    }
    let grays = layout.row(0.11, 0.08, GRAY_STEPS);
    for (i, at) in grays.into_iter().enumerate() {
        let value = i as f64 / (GRAY_STEPS - 1) as f64;
        let v = value as f32;
        cells.push((Patch::Gray { value }, at, Color32F::new(v, v, v, 1.0)));
    }
    let to_bt709 = rgb_to_rgb(&Primaries::BT2020, &Primaries::BT709).expect("both are D65");
    let primaries = [Gamut::Bt709, Gamut::Bt2020]
        .into_iter()
        .flat_map(|gamut| (0..3).map(move |channel| (gamut, channel)));
    for ((gamut, channel), at) in primaries.zip(layout.row(0.22, 0.1, 6)) {
        let light = primary(channel, color.reference_white.get());
        let light = match gamut {
            Gamut::Bt709 => light,
            Gamut::Bt2020 => to_bt709.apply(light),
        };
        cells.push((Patch::Primary { gamut, channel }, at, color.opaque(light)));
    }
    strip(&layout, color, &mut cells);
    cells.push((
        Patch::Backing,
        layout.bounds(),
        Color32F::new(0.0, 0.0, 0.0, 1.0),
    ));

    cells
        .into_iter()
        .zip(first_key..)
        .map(|((patch, rect, color), key)| PatternPatch {
            patch,
            solid: SceneSolid {
                key: OverlayKey(key),
                rect,
                color,
            },
        })
        .collect()
}

/// The comparison strip's cells, front to back within each row: kokeWM's translucent white
/// and its highlight, KWin's and linear's composites, and the bare highlight beside the
/// first row of each highlight.
fn strip(
    layout: &Layout,
    color: &PatternColor,
    cells: &mut Vec<(Patch, Rect<f64, GlobalLogical>, Color32F)>,
) {
    let plan = color.encode_plan();
    let to_bt709 = rgb_to_rgb(&Primaries::BT2020, &Primaries::BT709).expect("both are D65");
    let kwin = PeakRelative::new(&Primaries::BT2020, color.display.peak).expect("BT.2020");
    let white = [color.reference_white.get(); 3];
    // Six rows and a gap between the two highlights, from 0.36 of the box's height down.
    let row_height = 0.64 / 7.0;
    for (block, channel) in HIGHLIGHT_CHANNELS.into_iter().enumerate() {
        let highlight = primary(channel, color.highlight());
        let highlight_color = color.opaque(to_bt709.apply(highlight));
        for (row, alpha) in STRIP_ALPHAS.into_iter().enumerate() {
            let top = 0.36 + (block * 4 + row) as f64 * row_height;
            let [swatch, kokewm, peak_relative, linear] = layout.strip_row(top, row_height * 0.85);
            let a = alpha as f32;
            cells.push((
                Patch::Strip {
                    model: StripModel::KokeWm,
                    channel,
                    alpha,
                },
                kokewm,
                Color32F::new(a, a, a, a),
            ));
            cells.push((
                Patch::StripHighlight { channel, alpha },
                kokewm,
                highlight_color,
            ));
            for (model, m, at) in [
                (StripModel::KWin, &kwin as &dyn BlendModel, peak_relative),
                (StripModel::Linear, &LinearLight, linear),
            ] {
                let code = pq_code(m.composite(highlight, white, alpha));
                // `invert` fails for a zero reference white, and for a code outside [0, 1]:
                // PQ's encode clamps, so only a NaN composite gives one (KWin's model divides
                // by the display's peak: a zero peak). Such a degenerate output gets a black
                // cell.
                let [r, g, b] = plan.invert(code).unwrap_or([0.0; 3]);
                let shown = Color32F::new(r as f32, g as f32, b as f32, 1.0);
                cells.push((
                    Patch::Strip {
                        model,
                        channel,
                        alpha,
                    },
                    at,
                    shown,
                ));
            }
            if row == 0 {
                cells.push((Patch::Highlight { channel }, swatch, highlight_color));
            }
        }
    }
}

/// `light` on `channel` only.
fn primary(channel: usize, light: f64) -> [f64; 3] {
    let mut rgb = [0.0; 3];
    rgb[channel] = light;
    rgb
}

/// The PQ code values of BT.2020 light in cd/m².
fn pq_code(light: [f64; 3]) -> [f64; 3] {
    light.map(|v| TransferFunction::Pq.encode(v / TransferFunction::PQ_PEAK.get()))
}

/// Where the pattern goes on an output: a box over its right two thirds (the left third
/// stays free for the windows placed from the origin), inset by a margin, whose rows are
/// given as fractions of its height.
struct Layout {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

impl Layout {
    fn of(area: Rect<i32, GlobalLogical>) -> Self {
        let (w, h) = (f64::from(area.width()), f64::from(area.height()));
        let margin = 0.04 * w.min(h);
        let left = f64::from(area.left()) + w / 3.0;
        Self {
            left,
            top: f64::from(area.top()) + margin,
            width: (f64::from(area.right()) - margin - left).max(0.0),
            height: (h - 2.0 * margin).max(0.0),
        }
    }

    /// The whole box.
    fn bounds(&self) -> Rect<f64, GlobalLogical> {
        self.cell(self.left, 0.0, self.width, 1.0)
    }

    /// `n` cells across the box, from `top` for `height` (fractions of the box's height).
    fn row(&self, top: f64, height: f64, n: usize) -> Vec<Rect<f64, GlobalLogical>> {
        let pitch = self.width / n as f64;
        (0..n)
            .map(|i| self.cell(self.left + i as f64 * pitch, top, pitch * CELL_FILL, height))
            .collect()
    }

    /// The strip's row from `top` for `height`: the highlight's swatch, then kokeWM's,
    /// KWin's and linear's columns.
    fn strip_row(&self, top: f64, height: f64) -> [Rect<f64, GlobalLogical>; 4] {
        let swatch = self.cell(self.left, top, self.width * 0.12, height);
        let columns_left = self.left + self.width * 0.16;
        let pitch = self.width * 0.84 / 3.0;
        let column = |i: f64| self.cell(columns_left + i * pitch, top, pitch * CELL_FILL, height);
        [swatch, column(0.0), column(1.0), column(2.0)]
    }

    fn cell(&self, x: f64, top: f64, width: f64, height: f64) -> Rect<f64, GlobalLogical> {
        let size =
            Size::new(width.max(0.0), (height * self.height).max(0.0)).expect("not negative");
        Rect::new(Point::new(x, self.top + top * self.height), size).expect("a finite rectangle")
    }
}

#[cfg(test)]
mod tests {
    use koke_color::blend_models::{LinearLight, PeakRelative, RefWhiteExtended};
    use koke_color::{
        BlendModel, DisplayLuminance, Nits, OutputColor, Primaries, TransferFunction, rgb_to_rgb,
    };
    use koke_geom::{GlobalLogical, Point, Rect, Size};
    use smithay::backend::renderer::Color32F;

    use super::{Gamut, Patch, PatternColor, PatternPatch, StripModel, hdr_pattern};

    fn nits(v: f64) -> Nits {
        Nits::new(v).expect("a luminance")
    }

    /// DP-2 (S3) with SDR white at 203 cd/m².
    fn dp2() -> PatternColor {
        PatternColor {
            reference_white: nits(203.0),
            display: DisplayLuminance {
                peak: nits(1107.1),
                max_frame_average: nits(972.2),
                min: nits(0.1064),
            },
        }
    }

    fn area(w: i32, h: i32) -> Rect<i32, GlobalLogical> {
        Rect::new(Point::new(0, 0), Size::new(w, h).expect("a size")).expect("a rect")
    }

    fn rgb(c: Color32F) -> [f64; 3] {
        let [r, g, b, _] = c.components();
        [f64::from(r), f64::from(g), f64::from(b)]
    }

    /// The PQ code of BT.2020 light in cd/m².
    fn pq(light: [f64; 3]) -> [f64; 3] {
        light.map(|v| TransferFunction::Pq.encode(v / TransferFunction::PQ_PEAK.get()))
    }

    /// Code values agree to half a 10-bit code: the solids are f32, which moves the zero
    /// channels of BT.2020 primaries most (by about a quarter of a code, where PQ is
    /// steepest).
    fn assert_codes(what: &str, actual: [f64; 3], expected: [f64; 3]) {
        assert!(
            (0..3).all(|c| (actual[c] - expected[c]).abs() <= 0.5 / 1023.0),
            "{what}: codes {actual:?}, expected {expected:?}"
        );
    }

    fn primary(channel: usize, light: f64) -> [f64; 3] {
        let mut v = [0.0; 3];
        v[channel] = light;
        v
    }

    fn patches_of(patches: &[PatternPatch], keep: impl Fn(&Patch) -> bool) -> Vec<&PatternPatch> {
        patches.iter().filter(|p| keep(&p.patch)).collect()
    }

    /// The highlight is 1000 cd/m², under DP-2's peak (plan 4.5).
    const HIGHLIGHT: f64 = 1000.0;

    /// Plan 4.5: PQ steps from 0.1 to 10000 cd/m², SDR grays and the primaries at SDR
    /// white, each shown through the HDR10 encode as koke-color says: the steps and the
    /// primaries as the PQ codes of their light in BT.2020, the grays as their SDR codes.
    /// The independent golden (plan 6.2): SDR white at 203 cd/m² is PQ 0.5806.
    #[test]
    fn steps_grays_and_primaries_show_koke_colors_light() {
        let color = dp2();
        let plan = color.encode_plan();
        let patches = hdr_pattern(area(3840, 2160), &color, 100);

        let steps = patches_of(&patches, |p| matches!(p, Patch::PqStep { .. }));
        let luminances: Vec<f64> = steps
            .iter()
            .map(|p| match p.patch {
                Patch::PqStep { nits } => nits,
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(luminances.first(), Some(&0.1));
        assert_eq!(luminances.last(), Some(&10000.0));
        assert!(luminances.windows(2).all(|w| w[0] < w[1]), "{luminances:?}");
        assert!(luminances.contains(&203.0) && luminances.contains(&1000.0));
        for step in &steps {
            let Patch::PqStep { nits } = step.patch else {
                unreachable!()
            };
            assert_eq!(step.solid.color.components()[3], 1.0);
            assert_codes(
                &format!("{nits} cd/m²"),
                plan.apply(rgb(step.solid.color)),
                pq([nits; 3]),
            );
        }
        let white = steps
            .iter()
            .find(|p| p.patch == Patch::PqStep { nits: 203.0 })
            .expect("the 203 cd/m² step");
        assert_codes("SDR white", plan.apply(rgb(white.solid.color)), [0.5806; 3]);

        let grays = patches_of(&patches, |p| matches!(p, Patch::Gray { .. }));
        assert!(grays.len() >= 8, "{}", grays.len());
        let sdr = OutputColor::Sdr.encode_plan();
        for gray in &grays {
            let Patch::Gray { value } = gray.patch else {
                unreachable!()
            };
            assert!((0.0..=1.0).contains(&value));
            assert_codes(
                &format!("gray {value}"),
                sdr.apply(rgb(gray.solid.color)),
                [value; 3],
            );
        }

        let to_bt2020 = rgb_to_rgb(&Primaries::BT709, &Primaries::BT2020).expect("D65");
        let primaries = patches_of(&patches, |p| matches!(p, Patch::Primary { .. }));
        assert_eq!(primaries.len(), 6, "red, green and blue of both gamuts");
        for p in primaries {
            let Patch::Primary { gamut, channel } = p.patch else {
                unreachable!()
            };
            let light = primary(channel, 203.0);
            let light = match gamut {
                Gamut::Bt709 => to_bt2020.apply(light),
                Gamut::Bt2020 => light,
            };
            assert_codes(
                &format!("{gamut:?} {channel}"),
                plan.apply(rgb(p.solid.color)),
                pq(light),
            );
        }
    }

    /// Plan 4.5, G-B4: the comparison strip shows SDR white at α = 0.25, 0.5 and 0.75 over
    /// BT.2020 red and green highlights below the display's peak. kokeWM's column is a real
    /// translucent white over the highlight's solid, whose blend shows the light of
    /// `RefWhiteExtended`; KWin's and linear's columns are opaque solids that show the light
    /// of `PeakRelative` (at the display's peak) and of `LinearLight`.
    #[test]
    fn the_strip_shows_each_models_composite() {
        let color = dp2();
        let plan = color.encode_plan();
        let white = [203.0; 3];
        let kwin = PeakRelative::new(&Primaries::BT2020, color.display.peak).expect("D65");
        let kokewm = RefWhiteExtended::new(color.reference_white);
        let patches = hdr_pattern(area(3840, 2160), &color, 100);

        let highlights = patches_of(&patches, |p| matches!(p, Patch::Highlight { .. }));
        assert_eq!(highlights.len(), 2);
        for h in highlights {
            let Patch::Highlight { channel } = h.patch else {
                unreachable!()
            };
            assert_codes(
                &format!("highlight {channel}"),
                plan.apply(rgb(h.solid.color)),
                pq(primary(channel, HIGHLIGHT)),
            );
        }

        let mut rows = 0;
        for channel in [0, 1] {
            for alpha in [0.25, 0.5, 0.75] {
                let highlight = primary(channel, HIGHLIGHT);
                let find = |model| {
                    patches
                        .iter()
                        .find(|p| {
                            p.patch
                                == Patch::Strip {
                                    model,
                                    channel,
                                    alpha,
                                }
                        })
                        .unwrap_or_else(|| panic!("{model:?} {channel} {alpha}"))
                };
                for (model, m) in [
                    (StripModel::KWin, &kwin as &dyn BlendModel),
                    (StripModel::Linear, &LinearLight),
                ] {
                    let solid = &find(model).solid;
                    assert_eq!(solid.color.components()[3], 1.0, "{model:?} is opaque");
                    assert_codes(
                        &format!("{model:?} {channel} {alpha}"),
                        plan.apply(rgb(solid.color)),
                        pq(m.composite(highlight, white, alpha)),
                    );
                }

                let top = &find(StripModel::KokeWm).solid;
                let a = alpha as f32;
                assert_eq!(top.color.components(), [a, a, a, a], "translucent white");
                let under = patches
                    .iter()
                    .find(|p| p.patch == Patch::StripHighlight { channel, alpha })
                    .expect("the highlight under it");
                assert_eq!(under.solid.rect, top.rect, "the white covers its highlight");
                let below = rgb(under.solid.color);
                let shown: [f64; 3] =
                    std::array::from_fn(|c| f64::from(a) + (1.0 - f64::from(a)) * below[c]);
                assert_codes(
                    &format!("kokeWM {channel} {alpha}"),
                    plan.apply(shown),
                    pq(kokewm.composite(highlight, white, alpha)),
                );
                let order = |patch| {
                    patches
                        .iter()
                        .position(|p| p.patch == patch)
                        .expect("in the pattern")
                };
                assert!(
                    order(Patch::Strip {
                        model: StripModel::KokeWm,
                        channel,
                        alpha
                    }) < order(Patch::StripHighlight { channel, alpha }),
                    "the white is in front of its highlight"
                );
                rows += 1;
            }
        }
        assert_eq!(rows, 6);
    }

    /// Plan 4.5: on a display whose peak is at or below 1000 cd/m² (`nominal()`'s 1000, which
    /// the TTY uses until T3, and a 600 cd/m² one), the strip's highlights sit at 0.9 of the
    /// peak, strictly below it, so the monitor does not clip them; KWin's column blends
    /// relative to that peak.
    #[test]
    fn the_highlight_stays_below_a_low_peak() {
        let low = PatternColor {
            reference_white: nits(203.0),
            display: DisplayLuminance {
                peak: nits(600.0),
                max_frame_average: nits(350.0),
                min: nits(0.05),
            },
        };
        for color in [PatternColor::nominal(), low] {
            let peak = color.display.peak.get();
            let plan = color.encode_plan();
            let kwin = PeakRelative::new(&Primaries::BT2020, color.display.peak).expect("D65");
            let patches = hdr_pattern(area(1920, 1080), &color, 100);
            let highlights: Vec<_> = patches
                .iter()
                .filter_map(|p| match p.patch {
                    Patch::Highlight { channel } | Patch::StripHighlight { channel, .. } => {
                        Some((channel, p))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(
                highlights.len(),
                2 + 6,
                "{peak}: two bare, six under the white"
            );
            for (channel, p) in highlights {
                let shown = plan.apply(rgb(p.solid.color));
                assert_codes(
                    &format!("{peak}: {:?}", p.patch),
                    shown,
                    pq(primary(channel, 0.9 * peak)),
                );
                assert!(
                    shown[channel] < pq([peak; 3])[0] - 1.0 / 1023.0,
                    "{peak}: {:?} shows {shown:?}, at or above the peak",
                    p.patch
                );
            }
            for channel in [0, 1] {
                let strip = patches
                    .iter()
                    .find(|p| {
                        p.patch
                            == Patch::Strip {
                                model: StripModel::KWin,
                                channel,
                                alpha: 0.5,
                            }
                    })
                    .expect("KWin's column");
                assert_codes(
                    &format!("{peak}: KWin {channel}"),
                    plan.apply(rgb(strip.solid.color)),
                    pq(kwin.composite(primary(channel, 0.9 * peak), [203.0; 3], 0.5)),
                );
            }
        }
    }

    /// The source-over of the solids at one point, front to back over black, in blend
    /// space: what the GPU blends.
    fn shown_at(patches: &[PatternPatch], x: f64, y: f64) -> [f64; 3] {
        let mut shown = [0.0; 3];
        for p in patches.iter().rev() {
            let r = p.solid.rect;
            if x >= r.left() && x < r.right() && y >= r.top() && y < r.bottom() {
                let [cr, cg, cb, a] = p.solid.color.components().map(f64::from);
                let top = [cr, cg, cb];
                shown = std::array::from_fn(|c| top[c] + (1.0 - a) * shown[c]);
            }
        }
        shown
    }

    /// Plan 4.5 and T4's limit: the parts at or above 1000 cd/m² (on any BT.2020 channel)
    /// cover at most 5 % of the output, sampled every logical pixel center of a coarse grid,
    /// at several output sizes and peaks. Every solid lies inside the output and the
    /// opaque ones do not overlap (but for the backing they all lie on).
    #[test]
    fn bright_patches_cover_at_most_five_percent() {
        let sizes = [
            (3840, 2160),
            (1920, 1080),
            (1280, 720),
            (2560, 1600),
            (1080, 1920),
        ];
        for color in [dp2(), PatternColor::nominal()] {
            let plan = color.encode_plan();
            for (w, h) in sizes {
                let patches = hdr_pattern(area(w, h), &color, 100);
                for p in &patches {
                    let r = p.solid.rect;
                    assert!(
                        r.left() >= 0.0
                            && r.top() >= 0.0
                            && r.right() <= f64::from(w)
                            && r.bottom() <= f64::from(h),
                        "{w}x{h}: {:?} at {r:?}",
                        p.patch
                    );
                }
                let opaque: Vec<_> = patches
                    .iter()
                    .filter(|p| p.solid.color.components()[3] == 1.0)
                    .filter(|p| !matches!(p.patch, Patch::StripHighlight { .. } | Patch::Backing))
                    .collect();
                for (i, a) in opaque.iter().enumerate() {
                    for b in &opaque[i + 1..] {
                        assert!(
                            !a.solid.rect.intersects(&b.solid.rect),
                            "{w}x{h}: {:?} and {:?} overlap",
                            a.patch,
                            b.patch
                        );
                    }
                }

                let step = 4;
                let (mut bright, mut samples) = (0u64, 0u64);
                for y in (0..h).step_by(step) {
                    for x in (0..w).step_by(step) {
                        let shown = shown_at(&patches, f64::from(x) + 0.5, f64::from(y) + 0.5);
                        let light = plan
                            .apply(shown)
                            .map(|c| TransferFunction::Pq.decode(c) * 10000.0);
                        samples += 1;
                        if light.iter().any(|&l| l >= 999.5) {
                            bright += 1;
                        }
                    }
                }
                let share = bright as f64 / samples as f64;
                assert!(share > 0.0, "{w}x{h}: the pattern has bright parts");
                assert!(share <= 0.05, "{w}x{h}: {:.2} % bright", share * 100.0);
            }
        }
    }

    /// M1b T4: the pattern lies on black, whatever the windows under it show. Its back-most
    /// solid is opaque black and holds every other solid, so that a full-screen SDR white
    /// window under the pattern does not raise the frame's mean luminance past the brightness
    /// gate's 250 cd/m² (259 without it, on DP-2's mode).
    #[test]
    fn the_pattern_lies_on_black() {
        for (w, h) in [(3840, 2160), (1920, 1080), (1080, 1920)] {
            let patches = hdr_pattern(area(w, h), &dp2(), 100);
            let (back, others) = patches.split_last().expect("solids");
            assert_eq!(back.patch, Patch::Backing);
            assert_eq!(
                back.solid.color.components(),
                [0.0, 0.0, 0.0, 1.0],
                "{w}x{h}: {:?}",
                back.patch
            );
            let b = back.solid.rect;
            for p in others {
                let r = p.solid.rect;
                assert!(
                    r.left() >= b.left()
                        && r.top() >= b.top()
                        && r.right() <= b.right()
                        && r.bottom() <= b.bottom(),
                    "{w}x{h}: {:?} at {r:?} is not on the black at {b:?}",
                    p.patch
                );
            }
        }
    }

    /// Each solid has its own key, from `first_key` up.
    #[test]
    fn every_solid_has_its_own_key() {
        let patches = hdr_pattern(area(1920, 1080), &PatternColor::nominal(), 100);
        let mut keys: Vec<u64> = patches.iter().map(|p| p.solid.key.0).collect();
        keys.sort_unstable();
        let expected: Vec<u64> = (100..100 + patches.len() as u64).collect();
        assert_eq!(keys, expected);
    }

    /// Plan 3's defaults.
    #[test]
    fn the_nominal_output_is_plan_3s_defaults() {
        let nominal = PatternColor::nominal();
        assert_eq!(nominal.reference_white, nits(203.0));
        assert_eq!(nominal.display.peak, nits(1000.0));
        assert_eq!(nominal.display.max_frame_average, nits(400.0));
        assert_eq!(nominal.display.min, nits(0.005));
    }
}
