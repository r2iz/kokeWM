// SPDX-License-Identifier: GPL-3.0-or-later
//! The color an output is driven with (M1b 3, 4.5): SDR, or HDR10 from what the sink's EDID
//! says, the user's overrides and the defaults for what the EDID leaves out; and the
//! primaries of the display it drives, from the chromaticities its EDID states (m5b-plan
//! W6). Pure.

use std::ops::RangeInclusive;

use koke_color::{DisplayLuminance, ImageDescription, Nits, OutputColor, Primaries};

use crate::app::color::outputs::output_description;
use crate::backend::tty::color::{Colorspace, ConnectorColorState, HdrStaticMetadata};
use crate::backend::tty::edid::{Chromaticities, HdrSink};
use crate::output::configure::ColorOverrides;
use crate::output::drm::ScanoutDepth;

/// SDR white on an HDR output unless `outputs.toml`'s `sdr_white` or kokectl's `--sdr-white`
/// says otherwise: BT.2408's reference white, in cd/m².
pub(crate) const DEFAULT_REFERENCE_WHITE: f64 = 203.0;

/// The SDR whites `outputs.toml` and kokectl take, in cd/m² (the range of Windows' SDR
/// content brightness).
pub(crate) const REFERENCE_WHITE_RANGE: RangeInclusive<f64> = 80.0..=480.0;

/// The peaks `outputs.toml` and kokectl take over the EDID's, in cd/m²: from the lowest SDR
/// white to PQ's 10000.
pub(crate) const PEAK_RANGE: RangeInclusive<f64> = 80.0..=10_000.0;

/// The minimums `outputs.toml` and kokectl take over the EDID's, in cd/m²: from black to a
/// grey well inside what HDR_OUTPUT_METADATA's minimum carries (6.5535 cd/m²).
pub(crate) const MIN_RANGE: RangeInclusive<f64> = 0.0..=5.0;

/// The display's luminance, in cd/m², where the EDID leaves it out (M1b 3); the frame
/// average and the minimum never go above the peak ([`choose`]).
const FALLBACK_PEAK: f64 = 1000.0;
const FALLBACK_FRAME_AVERAGE: f64 = 400.0;
const FALLBACK_MIN: f64 = 0.005;

/// Whether an output is asked to show HDR (`--tty-hdr on|off`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum HdrMode {
    Off,
    On,
}

impl HdrMode {
    /// The other mode.
    pub(crate) fn toggled(self) -> Self {
        match self {
            Self::Off => Self::On,
            Self::On => Self::Off,
        }
    }
}

/// How one output is driven: its connector's color state, its scanout depth and its color
/// (which gives the encode). Only [`choose`] makes one, so the three always agree: SDR is
/// the SDR connector state (default colorimetry, no metadata, 8 bpc), 8 bits and
/// [`OutputColor::Sdr`]; HDR10 is BT2020_RGB with PQ metadata at 10 bpc, 10 bits and
/// [`OutputColor::Hdr10`] with the same luminance as the metadata.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct OutputColorChoice {
    connector: ConnectorColorState,
    depth: ScanoutDepth,
    color: OutputColor,
}

impl OutputColorChoice {
    fn sdr() -> Self {
        Self {
            connector: ConnectorColorState::SDR,
            depth: ScanoutDepth::Bits8,
            color: OutputColor::Sdr,
        }
    }

    fn hdr10(reference_white: Nits, display: DisplayLuminance) -> Self {
        let metadata = HdrStaticMetadata::bt2020_pq(
            display.peak.get(),
            display.max_frame_average.get(),
            display.min.get(),
        );
        Self {
            connector: ConnectorColorState {
                colorspace: Colorspace::Bt2020Rgb,
                hdr_metadata: Some(metadata),
                max_bpc: 10,
            },
            depth: ScanoutDepth::Bits10,
            color: OutputColor::Hdr10 {
                reference_white,
                display,
            },
        }
    }

    /// The connector's color state.
    pub(crate) fn connector(&self) -> &ConnectorColorState {
        &self.connector
    }

    /// The depth of the scanout buffers.
    pub(crate) fn depth(&self) -> ScanoutDepth {
        self.depth
    }

    /// The output's color, which gives the scene's encode.
    pub(crate) fn color(&self) -> &OutputColor {
        &self.color
    }
}

/// HDR was asked for a sink that cannot show it.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub(crate) enum ColorChoiceError {
    /// There is no EDID, or it has no HDR static metadata block that lists static metadata
    /// type 1 (the only type HDR_OUTPUT_METADATA carries).
    #[error("the sink states no HDR support (no HDR static metadata type 1 in its EDID)")]
    NoHdrSink,
    /// The sink's HDR static metadata does not list SMPTE ST 2084.
    #[error("the sink does not take PQ: {0}")]
    NoPq(HdrSink),
}

/// The color of an output in `mode`, on a sink whose EDID says `sink` (`None`: no EDID, or
/// no HDR static metadata type 1 in it, `edid::hdr_sink`).
///
/// HDR10 takes the luminance the EDID states (peak, frame average, minimum) for the
/// display, and its HDR metadata (MaxCLL is the peak, MaxFALL the frame average), with the
/// peak and the minimum of `overrides` over the EDID's (m5b-plan 3 の 28). What neither
/// states, or the EDID states as no luminance, is 1000, 400 and 0.005 cd/m², a missing peak
/// at least the stated frame average. Stated, overridden or not, the frame average and the
/// minimum are at most the peak (MaxFALL is at most MaxCLL by its definition, CTA-861.3, and
/// the kernel does not check it; ADR-008's clamp): an EDID that states a frame average above
/// its peak, or a peak override below it, gets the peak as the frame average. SDR white is
/// `overrides.reference_white`, or [`DEFAULT_REFERENCE_WHITE`].
///
/// Fails for HDR on a sink without HDR static metadata type 1 or without PQ; SDR does not
/// fail.
pub(crate) fn choose(
    mode: HdrMode,
    sink: Option<&HdrSink>,
    overrides: ColorOverrides,
) -> Result<OutputColorChoice, ColorChoiceError> {
    if mode == HdrMode::Off {
        return Ok(OutputColorChoice::sdr());
    }
    let sink = sink.ok_or(ColorChoiceError::NoHdrSink)?;
    if !sink.takes_pq() {
        return Err(ColorChoiceError::NoPq(sink.clone()));
    }
    let stated_average = stated(sink.max_frame_average);
    let peak = overrides
        .peak
        .map(Nits::get)
        .or_else(|| stated(sink.max_luminance))
        .unwrap_or_else(|| stated_average.map_or(FALLBACK_PEAK, |a| a.max(FALLBACK_PEAK)));
    let max_frame_average = stated_average.unwrap_or(FALLBACK_FRAME_AVERAGE).min(peak);
    let min = overrides
        .min
        .map(Nits::get)
        .or_else(|| stated(sink.min_luminance))
        .unwrap_or(FALLBACK_MIN)
        .min(peak);
    let nits = |cd| Nits::new(cd).expect("stated luminances and the fallbacks are luminances");
    let display = DisplayLuminance {
        peak: nits(peak),
        max_frame_average: nits(max_frame_average),
        min: nits(min),
    };
    let reference_white = overrides
        .reference_white
        .unwrap_or_else(|| Nits::new(DEFAULT_REFERENCE_WHITE).expect("the default is a luminance"));
    Ok(OutputColorChoice::hdr10(reference_white, display))
}

/// The display's primaries from the chromaticities its EDID states, if they make a color
/// space; none otherwise (the output then takes its color's, [`target_primaries`]).
///
/// The check is koke-color's [`Primaries::validated`] (ADR-029 決定 8, J-2364): every xy
/// on the chromaticity diagram, a triangle of at least [`Primaries::MIN_TRIANGLE_AREA`], the
/// white strictly inside it, and RGB → XYZ and its inverse finite.
pub(crate) fn edid_primaries(stated: &Chromaticities) -> Option<Primaries> {
    let Chromaticities {
        red,
        green,
        blue,
        white,
    } = *stated;
    Primaries::validated(red, green, blue, white).ok()
}

/// The image description an output driven with `choice` shows, on a display whose EDID
/// states the primaries `edid` (m5b-plan Q4, m5b-tables 1.4): the target is the display's
/// ([`target_primaries`]).
pub(crate) fn color_description(
    choice: &OutputColorChoice,
    edid: Option<&Primaries>,
) -> ImageDescription {
    let color = choice.color();
    output_description(color, target_primaries(edid, color))
}

/// The primaries of the display an output drives: its EDID's ([`edid_primaries`]), else
/// those of the output's color, BT.709 for SDR and BT.2020 for HDR10 (ADR-029 決定 32).
pub(crate) fn target_primaries(edid: Option<&Primaries>, color: &OutputColor) -> Primaries {
    match (edid, color) {
        (Some(edid), _) => *edid,
        (None, OutputColor::Sdr | OutputColor::SdrToneMapped { .. }) => Primaries::BT709,
        (None, OutputColor::Hdr10 { .. }) => Primaries::BT2020,
    }
}

/// The luminance the EDID states, unless it states none or no luminance (negative, NaN,
/// infinite).
fn stated(cd: Option<f64>) -> Option<f64> {
    cd.filter(|cd| Nits::new(*cd).is_ok())
}

#[cfg(test)]
mod tests {
    use koke_color::{DisplayLuminance, Nits, OutputColor, Primaries};
    use proptest::prelude::*;

    use super::{
        ColorChoiceError, HdrMode, OutputColorChoice, choose, color_description, edid_primaries,
        target_primaries,
    };
    use crate::backend::tty::color::{Colorspace, ConnectorColorState, HdrStaticMetadata};
    use crate::backend::tty::edid::{self, Chromaticities, HdrSink};
    use crate::output::configure::ColorOverrides;
    use crate::output::drm::ScanoutDepth;

    const SDR_ONLY: u8 = 0b0001;
    /// SDR, HDR gamma and PQ: DP-2 on this machine (S3).
    const SDR_HDR_PQ: u8 = 0b0111;
    /// SDR, HDR gamma and HLG, without PQ.
    const NO_PQ: u8 = 0b1011;

    fn nits(cd: f64) -> Nits {
        Nits::new(cd).unwrap()
    }

    fn sink(eotfs: u8, max: Option<f64>, average: Option<f64>, min: Option<f64>) -> HdrSink {
        HdrSink {
            eotfs,
            max_luminance: max,
            max_frame_average: average,
            min_luminance: min,
        }
    }

    /// DP-2 on this machine (S3): what hdr-probe read from its EDID.
    fn this_monitor() -> HdrSink {
        sink(SDR_HDR_PQ, Some(1107.1), Some(972.2), Some(0.1064))
    }

    fn display(peak: f64, max_frame_average: f64, min: f64) -> DisplayLuminance {
        DisplayLuminance {
            peak: nits(peak),
            max_frame_average: nits(max_frame_average),
            min: nits(min),
        }
    }

    fn assert_sdr(choice: &OutputColorChoice) {
        assert_eq!(*choice.connector(), ConnectorColorState::SDR);
        assert_eq!(choice.depth(), ScanoutDepth::Bits8);
        assert_eq!(*choice.color(), OutputColor::Sdr);
    }

    /// The HDR10 combination for a display of `luminance` with SDR white at
    /// `reference_white`.
    fn assert_hdr10(choice: &OutputColorChoice, reference_white: f64, luminance: DisplayLuminance) {
        assert_eq!(
            *choice.connector(),
            ConnectorColorState {
                colorspace: Colorspace::Bt2020Rgb,
                hdr_metadata: Some(HdrStaticMetadata::bt2020_pq(
                    luminance.peak.get(),
                    luminance.max_frame_average.get(),
                    luminance.min.get(),
                )),
                max_bpc: 10,
            }
        );
        assert_eq!(choice.depth(), ScanoutDepth::Bits10);
        assert_eq!(
            *choice.color(),
            OutputColor::Hdr10 {
                reference_white: nits(reference_white),
                display: luminance,
            }
        );
    }

    #[test]
    fn sdr_is_the_sdr_combination_whatever_the_sink() {
        let sinks = [
            None,
            Some(this_monitor()),
            Some(sink(SDR_ONLY, None, None, None)),
            Some(sink(NO_PQ, Some(400.0), None, None)),
        ];
        for sink in &sinks {
            let choice = choose(HdrMode::Off, sink.as_ref(), ColorOverrides::default());
            assert_sdr(&choice.unwrap());
        }
        let white = overrides(Some(300.0), None, None);
        assert_sdr(&choose(HdrMode::Off, Some(&this_monitor()), white).unwrap());
    }

    /// The metadata of this monitor: its EDID's 1107.1 / 972.2 / 0.1064 cd/m², which the
    /// blob rounds to 1107 cd/m² (MaxCLL too), MaxFALL 972 and 1064 × 0.0001 cd/m².
    #[test]
    fn hdr_on_this_monitor_takes_its_edid_luminance() {
        let choice = choose(
            HdrMode::On,
            Some(&this_monitor()),
            ColorOverrides::default(),
        )
        .unwrap();

        assert_hdr10(&choice, 203.0, display(1107.1, 972.2, 0.1064));
        let metadata = choice.connector().hdr_metadata.unwrap();
        assert_eq!(metadata.eotf, HdrStaticMetadata::EOTF_ST2084);
        assert_eq!(
            (
                metadata.max_mastering_luminance,
                metadata.max_cll,
                metadata.max_fall,
                metadata.min_mastering_luminance,
            ),
            (1107, 1107, 972, 1064)
        );
    }

    #[test]
    fn hdr_without_an_hdr_block_or_pq_is_refused() {
        assert_eq!(
            choose(HdrMode::On, None, ColorOverrides::default()),
            Err(ColorChoiceError::NoHdrSink)
        );
        let hlg_only = sink(NO_PQ, Some(1000.0), Some(400.0), Some(0.05));
        assert_eq!(
            choose(HdrMode::On, Some(&hlg_only), ColorOverrides::default()),
            Err(ColorChoiceError::NoPq(hlg_only))
        );
        let sdr_only = sink(SDR_ONLY, None, None, None);
        assert!(matches!(
            choose(HdrMode::On, Some(&sdr_only), ColorOverrides::default()),
            Err(ColorChoiceError::NoPq(_))
        ));
    }

    /// The plan's fallbacks (M1b 3): 1000 / 400 / 0.005 cd/m² for what the EDID leaves out.
    #[test]
    fn luminance_the_edid_leaves_out_falls_back() {
        let none = sink(SDR_HDR_PQ, None, None, None);
        let choice = choose(HdrMode::On, Some(&none), ColorOverrides::default()).unwrap();
        assert_hdr10(&choice, 203.0, display(1000.0, 400.0, 0.005));
        let metadata = choice.connector().hdr_metadata.unwrap();
        assert_eq!(
            (
                metadata.max_mastering_luminance,
                metadata.max_cll,
                metadata.max_fall,
                metadata.min_mastering_luminance,
            ),
            (1000, 1000, 400, 50)
        );

        let no_minimum = sink(SDR_HDR_PQ, Some(1107.1), Some(972.2), None);
        let choice = choose(HdrMode::On, Some(&no_minimum), ColorOverrides::default());
        assert_hdr10(&choice.unwrap(), 203.0, display(1107.1, 972.2, 0.005));

        let peak_only = sink(SDR_HDR_PQ, Some(600.0), None, None);
        let choice = choose(HdrMode::On, Some(&peak_only), ColorOverrides::default());
        assert_hdr10(&choice.unwrap(), 203.0, display(600.0, 400.0, 0.005));
    }

    /// MaxFALL is at most MaxCLL, so a fallback never puts the frame average above the
    /// peak: a sink that states only a peak below 400 cd/m² gets its peak as the frame
    /// average, and one that states only a frame average above 1000 cd/m² gets it as the
    /// peak.
    #[test]
    fn a_fallback_never_puts_the_frame_average_above_the_peak() {
        let dim_peak_only = sink(SDR_HDR_PQ, Some(300.0), None, None);
        let choice = choose(HdrMode::On, Some(&dim_peak_only), ColorOverrides::default()).unwrap();
        assert_hdr10(&choice, 203.0, display(300.0, 300.0, 0.005));
        let metadata = choice.connector().hdr_metadata.unwrap();
        assert_eq!((metadata.max_cll, metadata.max_fall), (300, 300));

        let bright_average_only = sink(SDR_HDR_PQ, None, Some(1500.0), None);
        let choice = choose(
            HdrMode::On,
            Some(&bright_average_only),
            ColorOverrides::default(),
        )
        .unwrap();
        assert_hdr10(&choice, 203.0, display(1500.0, 1500.0, 0.005));
        let metadata = choice.connector().hdr_metadata.unwrap();
        assert_eq!((metadata.max_cll, metadata.max_fall), (1500, 1500));
    }

    /// A block whose peak byte is 0 (`[.., 0, 137, 25]`, which `edid::hdr_sink` reads as no
    /// peak, a frame average of 972.2 cd/m² and no minimum): the peak falls back to
    /// 1000 cd/m², the frame average stays the stated one and the minimum falls back.
    #[test]
    fn a_sink_that_states_no_peak_keeps_its_frame_average() {
        let no_peak = sink(SDR_HDR_PQ, None, Some(972.2), None);

        let choice = choose(HdrMode::On, Some(&no_peak), ColorOverrides::default()).unwrap();

        assert_hdr10(&choice, 203.0, display(1000.0, 972.2, 0.005));
        let metadata = choice.connector().hdr_metadata.unwrap();
        assert_eq!(
            (
                metadata.max_mastering_luminance,
                metadata.max_cll,
                metadata.max_fall,
                metadata.min_mastering_luminance,
            ),
            (1000, 1000, 972, 50)
        );
    }

    /// MaxFALL is at most MaxCLL by its definition (CTA-861.3), and the kernel does not check
    /// it: a frame average the EDID states above its peak is cut to the peak (B3-11). An
    /// EDID can state that: the codes 100 and 150 are a peak of 436.2 and a frame average of
    /// 1288.4 cd/m². The peak is kept (not raised to the frame average): the display claims
    /// no more than it stated.
    #[test]
    fn a_frame_average_the_edid_states_above_its_peak_is_cut_to_the_peak() {
        let contradicting = sink(SDR_HDR_PQ, Some(400.0), Some(1000.0), Some(0.04));
        let choice = choose(HdrMode::On, Some(&contradicting), ColorOverrides::default()).unwrap();
        assert_hdr10(&choice, 203.0, display(400.0, 400.0, 0.04));
        let metadata = choice.connector().hdr_metadata.unwrap();
        assert_eq!(
            (
                metadata.max_mastering_luminance,
                metadata.max_cll,
                metadata.max_fall
            ),
            (400, 400, 400)
        );

        let code = |cv: f64| 50.0 * 2f64.powf(cv / 32.0);
        let (peak, average) = (code(100.0), code(150.0));
        let from_codes = sink(SDR_HDR_PQ, Some(peak), Some(average), None);
        let choice = choose(HdrMode::On, Some(&from_codes), ColorOverrides::default()).unwrap();
        assert_hdr10(&choice, 203.0, display(peak, peak, 0.005));
        let metadata = choice.connector().hdr_metadata.unwrap();
        assert_eq!((metadata.max_cll, metadata.max_fall), (436, 436));
    }

    /// The minimum is at most the peak too. The EDID cannot state more (its minimum is a
    /// hundredth of its peak at most), but a sink made in the crate can.
    #[test]
    fn a_minimum_above_the_peak_is_cut_to_the_peak() {
        let contradicting = sink(SDR_HDR_PQ, Some(400.0), Some(300.0), Some(500.0));

        let choice = choose(HdrMode::On, Some(&contradicting), ColorOverrides::default());

        assert_hdr10(&choice.unwrap(), 203.0, display(400.0, 300.0, 400.0));
    }

    /// A luminance that is no luminance (negative, NaN, infinite) counts as left out.
    #[test]
    fn luminance_that_is_no_luminance_falls_back() {
        let broken = sink(SDR_HDR_PQ, Some(f64::NAN), Some(-1.0), Some(f64::INFINITY));
        let choice = choose(HdrMode::On, Some(&broken), ColorOverrides::default());
        assert_hdr10(&choice.unwrap(), 203.0, display(1000.0, 400.0, 0.005));
    }

    /// An SDR white sets SDR white only: the display's luminance and the metadata stay the
    /// EDID's.
    #[test]
    fn the_reference_white_override_sets_sdr_white_only() {
        let white = overrides(Some(120.0), None, None);
        let choice = choose(HdrMode::On, Some(&this_monitor()), white).unwrap();
        assert_hdr10(&choice, 120.0, display(1107.1, 972.2, 0.1064));

        let default = choose(
            HdrMode::On,
            Some(&this_monitor()),
            ColorOverrides::default(),
        );
        assert_eq!(
            choice.connector(),
            default.unwrap().connector(),
            "SDR white is not in the metadata"
        );
    }

    /// Overrides of SDR white, the peak and the minimum, in cd/m².
    fn overrides(white: Option<f64>, peak: Option<f64>, min: Option<f64>) -> ColorOverrides {
        ColorOverrides {
            reference_white: white.map(nits),
            peak: peak.map(nits),
            min: min.map(nits),
        }
    }

    /// m5b-plan 3 の 28: a peak override takes the place of the EDID's peak, in the display
    /// and in the metadata; the frame average the EDID states stays at most the peak
    /// (ADR-008's clamp, B3-11), so a peak below it brings it down.
    #[test]
    fn a_peak_override_replaces_the_edids_and_the_frame_average_stays_below_it() {
        let lower = choose(
            HdrMode::On,
            Some(&this_monitor()),
            overrides(None, Some(600.0), None),
        )
        .unwrap();
        assert_hdr10(&lower, 203.0, display(600.0, 600.0, 0.1064));
        let metadata = lower.connector().hdr_metadata.unwrap();
        assert_eq!(
            (
                metadata.max_mastering_luminance,
                metadata.max_cll,
                metadata.max_fall
            ),
            (600, 600, 600)
        );

        let higher = choose(
            HdrMode::On,
            Some(&this_monitor()),
            overrides(Some(250.0), Some(2000.0), None),
        );
        assert_hdr10(&higher.unwrap(), 250.0, display(2000.0, 972.2, 0.1064));
    }

    /// A minimum override takes the place of the EDID's minimum: 0 for a panel that is
    /// black, as an OLED is, and over the 0.005 cd/m² default where the EDID states none.
    #[test]
    fn a_minimum_override_replaces_the_edids() {
        let black = choose(
            HdrMode::On,
            Some(&this_monitor()),
            overrides(None, None, Some(0.0)),
        )
        .unwrap();
        assert_hdr10(&black, 203.0, display(1107.1, 972.2, 0.0));
        assert_eq!(
            black
                .connector()
                .hdr_metadata
                .unwrap()
                .min_mastering_luminance,
            0
        );

        let none = sink(SDR_HDR_PQ, None, None, None);
        let choice = choose(HdrMode::On, Some(&none), overrides(None, None, Some(0.05)));
        assert_hdr10(&choice.unwrap(), 203.0, display(1000.0, 400.0, 0.05));
    }

    /// A peak override where the EDID states none sets the peak; the frame average falls
    /// back to 400 cd/m² at most that peak.
    #[test]
    fn a_peak_override_stands_in_for_a_peak_the_edid_leaves_out() {
        let none = sink(SDR_HDR_PQ, None, None, None);
        let bright = choose(HdrMode::On, Some(&none), overrides(None, Some(600.0), None));
        assert_hdr10(&bright.unwrap(), 203.0, display(600.0, 400.0, 0.005));
        let dim = choose(HdrMode::On, Some(&none), overrides(None, Some(300.0), None));
        assert_hdr10(&dim.unwrap(), 203.0, display(300.0, 300.0, 0.005));
        let average_only = sink(SDR_HDR_PQ, None, Some(1500.0), None);
        let choice = choose(
            HdrMode::On,
            Some(&average_only),
            overrides(None, Some(1200.0), None),
        );
        assert_hdr10(&choice.unwrap(), 203.0, display(1200.0, 1200.0, 0.005));
    }

    /// ADR-008's clamp holds for the overrides too: a minimum above the peak, overridden or
    /// stated, is cut to the peak.
    #[test]
    fn an_overridden_minimum_above_the_peak_is_cut_to_it() {
        let dim = sink(SDR_HDR_PQ, Some(2.0), None, None);
        let choice = choose(HdrMode::On, Some(&dim), overrides(None, None, Some(5.0)));
        assert_hdr10(&choice.unwrap(), 203.0, display(2.0, 2.0, 2.0));

        let choice = choose(
            HdrMode::On,
            Some(&this_monitor()),
            overrides(None, Some(80.0), Some(100.0)),
        );
        assert_hdr10(&choice.unwrap(), 203.0, display(80.0, 80.0, 80.0));
    }

    /// The overrides are HDR's: SDR stays the SDR combination.
    #[test]
    fn overrides_leave_sdr_alone() {
        let all = overrides(Some(300.0), Some(600.0), Some(0.0));
        assert_sdr(&choose(HdrMode::Off, Some(&this_monitor()), all).unwrap());
    }

    fn fixture(connector: &str) -> Vec<u8> {
        let path = format!(
            "{}/tests/fixtures/edid/{connector}.bin",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn xy(x: u16, y: u16) -> [f64; 2] {
        [f64::from(x) / 1024.0, f64::from(y) / 1024.0]
    }

    fn chromaticities(
        red: [f64; 2],
        green: [f64; 2],
        blue: [f64; 2],
        white: [f64; 2],
    ) -> Chromaticities {
        Chromaticities {
            red,
            green,
            blue,
            white,
        }
    }

    /// m5b-plan 3 の 27: the chromaticities of this machine's three monitors make color
    /// spaces, and are the displays' primaries as stated (10-bit codes over 1024).
    #[test]
    fn the_monitors_of_this_machine_state_primaries_that_make_a_color_space() {
        let white = xy(321, 337);
        for (connector, red, green, blue) in [
            ("DP-2", xy(703, 311), xy(212, 756), xy(156, 45)),
            ("DP-4", xy(660, 348), xy(329, 625), xy(159, 47)),
            ("HDMI-A-2", xy(667, 348), xy(327, 638), xy(157, 62)),
        ] {
            let stated = edid::chromaticities(&fixture(connector)).expect("a base block");

            assert_eq!(
                edid_primaries(&stated),
                Some(Primaries::new(red, green, blue, white).unwrap()),
                "{connector}"
            );
        }
    }

    /// What makes no color space is none: zeros (an EDID that states nothing), primaries on
    /// one line or nearly so, a white outside the triangle or on its edge, and a point off
    /// the chromaticity diagram's square (x + y over 1).
    #[test]
    fn chromaticities_that_make_no_color_space_are_none() {
        let (red, green, blue, d65) = ([0.64, 0.33], [0.30, 0.60], [0.15, 0.06], [0.3127, 0.329]);
        let cases = [
            (
                "zeros",
                chromaticities([0.0; 2], [0.0; 2], [0.0; 2], [0.0; 2]),
            ),
            (
                "a line",
                chromaticities([0.6, 0.3], [0.4, 0.35], [0.2, 0.4], [0.4, 0.35]),
            ),
            (
                "a sliver",
                chromaticities([0.64, 0.33], [0.30, 0.60], [0.47, 0.4655], [0.47, 0.4651]),
            ),
            (
                "white outside",
                chromaticities(red, green, blue, [0.7, 0.25]),
            ),
            (
                "white on an edge",
                chromaticities([0.5, 0.25], [0.25, 0.5], [0.125, 0.125], [0.375, 0.375]),
            ),
            ("white at a primary", chromaticities(red, green, blue, red)),
            (
                "off the square",
                chromaticities([0.7, 0.4], green, blue, d65),
            ),
            (
                "a white of y = 0",
                chromaticities(red, green, blue, [0.3, 0.0]),
            ),
        ];
        for (what, stated) in cases {
            assert_eq!(edid_primaries(&stated), None, "{what}");
        }
        let bt709 = chromaticities(red, green, blue, d65);
        assert!(edid_primaries(&bt709).is_some(), "BT.709 itself");
    }

    /// The check is koke-color's `Primaries::validated` (ADR-029 決定 8), area threshold
    /// included: a narrow gamut of area 9e-4 that it takes is the display's too.
    #[test]
    fn the_edids_primaries_are_checked_as_koke_color_validates_them() {
        let (red, green, blue, white) = ([0.35, 0.33], [0.32, 0.36], [0.31, 0.31], [0.326, 0.333]);
        let expected = Primaries::validated(red, green, blue, white).expect("a narrow gamut");

        assert_eq!(
            edid_primaries(&chromaticities(red, green, blue, white)),
            Some(expected)
        );
    }

    /// ADR-029 決定 32: the EDID's primaries where they make a color space, else the output
    /// color's: BT.709 for SDR, BT.2020 for HDR10.
    #[test]
    fn the_target_primaries_are_the_edids_else_the_colors() {
        let hdr10 = *choose(
            HdrMode::On,
            Some(&this_monitor()),
            ColorOverrides::default(),
        )
        .unwrap()
        .color();
        let stated = edid::chromaticities(&fixture("DP-2")).expect("a base block");
        let dp2 = edid_primaries(&stated).expect("a color space");

        assert_eq!(target_primaries(Some(&dp2), &OutputColor::Sdr), dp2);
        assert_eq!(target_primaries(Some(&dp2), &hdr10), dp2);
        assert_eq!(target_primaries(None, &OutputColor::Sdr), Primaries::BT709);
        assert_eq!(target_primaries(None, &hdr10), Primaries::BT2020);
    }

    #[test]
    fn hdr_mode_toggles_between_the_two() {
        assert_eq!(HdrMode::Off.toggled(), HdrMode::On);
        assert_eq!(HdrMode::On.toggled(), HdrMode::Off);
    }

    fn luminance() -> impl Strategy<Value = Option<f64>> {
        prop_oneof![
            Just(None),
            (0.0..20_000.0f64).prop_map(Some),
            prop::num::f64::ANY.prop_map(Some),
        ]
    }

    fn any_sink() -> impl Strategy<Value = Option<HdrSink>> {
        prop::option::of(
            (any::<u8>(), luminance(), luminance(), luminance())
                .prop_map(|(eotfs, max, average, min)| sink(eotfs, max, average, min)),
        )
    }

    /// m5b-plan Q4 (J-2462, ADR-029 decision 32): from the raw EDID to the description the
    /// output is advertised with: DP-2's EDID states its display's primaries, which are the
    /// target of its description in SDR and in HDR10; an EDID whose chromaticities make no
    /// color space (zeros) is passed over with one DEBUG as its head is read, and the target
    /// is then the color's own (BT.709, BT.2020).
    #[test]
    fn the_edids_primaries_are_the_target_of_the_outputs_description() {
        use crate::app::tty::outputs::HeadFacts;
        use crate::testkit::fake_tty::dp2_connector;

        let path = format!(
            "{}/tests/fixtures/edid/DP-2.bin",
            env!("CARGO_MANIFEST_DIR")
        );
        let edid = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let sdr = choose(HdrMode::Off, None, ColorOverrides::default()).unwrap();
        let hdr = choose(
            HdrMode::On,
            Some(&this_monitor()),
            ColorOverrides::default(),
        )
        .unwrap();

        let stated = HeadFacts::read(dp2_connector(), Some(&edid));
        let display = stated.primaries.expect("DP-2's EDID states its primaries");
        for choice in [sdr, hdr] {
            let description = color_description(&choice, stated.primaries.as_ref());
            assert_eq!(
                description.mastering_primaries(),
                Some(display),
                "{choice:?}"
            );
        }

        let mut zeros = edid;
        zeros[25..35].fill(0);
        let (unstated, log) =
            crate::testkit::log_capture::capture(|| HeadFacts::read(dp2_connector(), Some(&zeros)));
        let passed_over = log.lines(
            "the EDID's chromaticities make no color space; the output takes its color's primaries",
        );
        assert_eq!(passed_over.len(), 1, "{log:?}");
        assert_eq!(passed_over[0].level, tracing::Level::DEBUG);
        let target = |choice| {
            color_description(&choice, unstated.primaries.as_ref())
                .mastering_primaries()
                .expect("a target")
        };
        assert_eq!(target(sdr), Primaries::BT709);
        assert_eq!(target(hdr), Primaries::BT2020);
    }

    proptest! {
        /// Whatever the mode, the sink and the overrides, a choice is one of the two
        /// combinations, HDR10 exactly when HDR is asked for a sink that takes PQ, and an
        /// HDR10 display's frame average and minimum are never above its peak (MaxFALL at
        /// most MaxCLL, B3-11), whatever the EDID states.
        #[test]
        fn a_choice_is_only_ever_sdr_or_hdr10(
            hdr in any::<bool>(),
            sink in any_sink(),
            white in prop::option::of(0.0..10_000.0f64),
            peak in prop::option::of(0.0..10_000.0f64),
            min in prop::option::of(0.0..10.0f64),
        ) {
            let mode = if hdr { HdrMode::On } else { HdrMode::Off };
            let overrides = overrides(white, peak, min);
            let takes_pq = sink.as_ref().is_some_and(HdrSink::takes_pq);

            match choose(mode, sink.as_ref(), overrides) {
                Ok(choice) => match *choice.color() {
                    OutputColor::Sdr => {
                        prop_assert_eq!(mode, HdrMode::Off);
                        assert_sdr(&choice);
                    }
                    OutputColor::Hdr10 { reference_white, display } => {
                        prop_assert!(hdr && takes_pq);
                        prop_assert_eq!(reference_white.get(), white.unwrap_or(203.0));
                        assert_hdr10(&choice, reference_white.get(), display);
                        let sink = sink.as_ref().unwrap();
                        prop_assert!(
                            display.max_frame_average <= display.peak,
                            "{display:?} from {sink}"
                        );
                        prop_assert!(display.min <= display.peak, "{display:?} from {sink}");
                        if let Some(peak) = peak {
                            prop_assert_eq!(display.peak.get(), peak);
                        }
                        if let Some(min) = min {
                            prop_assert_eq!(display.min.get(), min.min(display.peak.get()));
                        }
                    }
                    OutputColor::SdrToneMapped { .. } => {
                        prop_assert!(false, "an output's choice is never the capture's color");
                    }
                },
                Err(e) => {
                    prop_assert!(hdr && !takes_pq, "{e}");
                }
            }
        }
    }
}
