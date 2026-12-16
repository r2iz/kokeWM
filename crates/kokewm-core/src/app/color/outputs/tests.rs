// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m5b-plan Q4, 4.3): the three colors and the drawing epoch of an output, the image
//! description an output shows (m5b-tables 1.4), and the identities of the advertised
//! descriptions.

use koke_color::{
    DescriptionKind, DisplayLuminance, NamedPrimaries, Nits, OutputColor, Primaries, Tf,
};

use koke_resource::census::Census;

use super::{OutputColorEpoch, OutputColorStates, OutputColors, output_description};
use crate::app::color::descriptions::Descriptions;
use crate::input::OutputId;

fn nits(cd: f64) -> Nits {
    Nits::new(cd).expect("a luminance")
}

/// DP-2 on this machine: its EDID's 1107.1 / 972.2 / 0.1064 cd/m², SDR white at 250.
fn dp2_hdr() -> OutputColor {
    OutputColor::Hdr10 {
        reference_white: nits(250.0),
        display: DisplayLuminance {
            peak: nits(1107.1),
            max_frame_average: nits(972.2),
            min: nits(0.1064),
        },
    }
}

/// A display's primaries as an EDID states them (DP-2's, rounded to 1/1024).
fn panel() -> Primaries {
    Primaries::validated(
        [0.6787, 0.3125],
        [0.2754, 0.6445],
        [0.1494, 0.0605],
        [0.3125, 0.3291],
    )
    .expect("a gamut")
}

/// ADR-029 decision 34 (CP-M5b-0 D-4): a new color is drawn at a new epoch before anything
/// of it is shown; it is presented once a frame of that epoch was shown, and not by a frame
/// of an older epoch; the same color again is no new epoch.
#[test]
fn a_new_color_is_drawn_at_a_new_epoch_and_presented_once_a_frame_of_it_was_shown() {
    let mut states = OutputColorStates::new('s');
    let first = states.epoch();

    let drawn = states.apply('h');

    assert!(drawn > first);
    assert_eq!((*states.applied(), *states.presented()), ('h', 's'));
    assert_eq!(states.shown(first), None, "a frame of the old color");
    assert_eq!(*states.presented(), 's');
    assert_eq!(states.shown(drawn), Some('h'));
    assert_eq!(*states.presented(), 'h');
    assert_eq!(states.shown(drawn), None, "presented already");
    assert_eq!(states.apply('h'), drawn, "the same color: the same epoch");
}

/// ADR-029 decision 34: a rollback draws the old color at another new epoch (the first
/// frame of the new one was never shown), and presents nothing new.
#[test]
fn a_rollback_draws_the_old_color_at_a_new_epoch_and_presents_nothing_new() {
    let mut states = OutputColorStates::new('s');
    let forward = states.apply('h');

    let back = states.apply('s');

    assert!(back > forward);
    assert_eq!(states.shown(back), None, "the presented color is the same");
    assert_eq!(states.shown(forward), None, "an older epoch");
    assert_eq!((*states.applied(), *states.presented()), ('s', 's'));
}

/// The desired color is what the output is to show, apart from what it draws.
#[test]
fn the_desired_color_is_kept_apart_from_the_applied_one() {
    let mut states = OutputColorStates::new('s');
    states.desire('h');
    assert_eq!(
        (*states.desired(), *states.applied(), states.epoch()),
        ('h', 's', OutputColorEpoch::default())
    );
}

/// m5b-tables 1.4: an SDR output is gamma22 on sRGB's primaries, 0.2 cd/m² black and the
/// maximum and the reference white at 203 cd/m²; its target is the display's primaries and
/// that range, without max_cll or max_fall.
#[test]
fn an_sdr_outputs_description_is_gamma22_on_srgb_with_the_displays_primaries() {
    let description = output_description(&OutputColor::Sdr, panel());

    assert_eq!(description.kind(), DescriptionKind::Parametric);
    assert_eq!(description.tf(), Tf::Gamma22);
    assert_eq!(description.named_primaries(), Some(NamedPrimaries::Srgb));
    let l = description.luminance();
    assert_eq!(
        [l.black(), l.unit(), l.reference_white()].map(Nits::get),
        [0.2, 203.0, 203.0]
    );
    assert_eq!(description.mastering_primaries(), Some(panel()));
    let target = description
        .mastering_luminance()
        .expect("a target luminance");
    assert_eq!([target.min().get(), target.max().get()], [0.2, 203.0]);
    assert_eq!(
        (description.max_cll(), description.max_fall()),
        (None, None)
    );
}

/// m5b-tables 1.4 (J-2347): an HDR10 output is st2084_pq on BT.2020's primaries, 0 / 10000
/// / SDR white; its target is the display's primaries, its minimum and peak, max_cll its
/// peak and max_fall its frame average.
#[test]
fn an_hdr10_outputs_description_is_pq_on_bt2020_with_the_displays_volume() {
    let description = output_description(&dp2_hdr(), panel());

    assert_eq!(description.tf(), Tf::St2084Pq);
    assert_eq!(description.named_primaries(), Some(NamedPrimaries::Bt2020));
    let l = description.luminance();
    assert_eq!(
        [l.black(), l.unit(), l.reference_white()].map(Nits::get),
        [0.0, 10_000.0, 250.0]
    );
    assert_eq!(description.mastering_primaries(), Some(panel()));
    let target = description
        .mastering_luminance()
        .expect("a target luminance");
    assert_eq!([target.min().get(), target.max().get()], [0.1064, 1107.1]);
    assert_eq!(description.max_cll(), Some(nits(1107.1)));
    assert_eq!(description.max_fall(), Some(nits(972.2)));
}

/// K5's `SdrToneMapped` (an HDR output's capture tone-mapped to SDR) is described as SDR:
/// its image is SDR, whatever the HDR display shows.
#[test]
fn a_tone_mapped_capture_is_described_as_sdr() {
    let tone_mapped = OutputColor::SdrToneMapped {
        reference_white: nits(203.0),
        source: DisplayLuminance {
            peak: nits(1000.0),
            max_frame_average: nits(400.0),
            min: nits(0.05),
        },
    };
    assert_eq!(
        output_description(&tone_mapped, Primaries::BT709),
        output_description(&OutputColor::Sdr, Primaries::BT709)
    );
}

/// A display whose minimum is not below its peak (an EDID that says so; ADR-008's clamp
/// keeps it at the peak) has its target minimum taken as 0.
#[test]
fn a_minimum_at_the_peak_is_taken_as_black() {
    let color = OutputColor::Hdr10 {
        reference_white: nits(203.0),
        display: DisplayLuminance {
            peak: nits(400.0),
            max_frame_average: nits(400.0),
            min: nits(400.0),
        },
    };
    let target = output_description(&color, Primaries::BT2020)
        .mastering_luminance()
        .expect("a target luminance");
    assert_eq!([target.min().get(), target.max().get()], [0.0, 400.0]);
}

/// m5b-tables 1.5 (the wave-2 integration tied Q4 to Q2's ledger): an output is advertised
/// with a record of the ledger. The same description again keeps the record, another is a
/// new record with a new identity, and two outputs that show one description share its
/// record while it lives.
#[test]
fn each_output_is_advertised_with_a_record_of_the_ledger() {
    let census = Census::default();
    let mut ledger = Descriptions::new(&census, 16);
    let mut colors = OutputColors::default();
    let (a, b) = (OutputId(1), OutputId(2));
    let sdr = output_description(&OutputColor::Sdr, Primaries::BT709);
    colors.presented(a, ledger.insert_own(sdr));
    colors.presented(b, ledger.insert_own(sdr));
    let identity =
        |colors: &OutputColors, id| colors.record(id).expect("advertised").wide_identity();
    let first = identity(&colors, a);
    assert_eq!(identity(&colors, b), first, "one description, one record");

    colors.presented(a, ledger.insert_own(sdr));
    assert_eq!(identity(&colors, a), first, "the same description");
    colors.presented(
        a,
        ledger.insert_own(output_description(&dp2_hdr(), panel())),
    );
    assert_ne!(identity(&colors, a), first, "another description");
    assert_eq!(identity(&colors, b), first);

    colors.remove(a);
    assert!(colors.record(a).is_none(), "gone");
}
