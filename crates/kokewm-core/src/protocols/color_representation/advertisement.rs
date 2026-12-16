// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokeWM offers of color-representation-v1 (m5b-plan 4.8, m5b-tables 2.5; ADR-029
//! decision 21) and which values its setters take: every alpha mode; the identity in full
//! range and BT.601, BT.709 and BT.2020 in both ranges, which the YUV path decodes
//! (`koke_color::ycbcr`); every chroma location, which the protocol gives no way to
//! advertise. Every value of the protocol's enums has a row, offered or not.
//!
//! The protocol's XML is the source of truth: the tests read the fetched copy and fail when
//! one of its values has no row here.

use koke_color::ycbcr::{ChromaLocation, YcbcrCoefficients, YcbcrModel, YcbcrRange};
use smithay::reexports::wayland_server::WEnum;
use wayland_protocols::wp::color_representation::v1::server::{
    wp_color_representation_manager_v1::WpColorRepresentationManagerV1,
    wp_color_representation_surface_v1::{self as surface, Coefficients, Range},
};

use super::representation::AlphaMode;

/// The version of the global: the only one the XML defines.
pub(crate) const VERSION: u32 = 1;

/// Every alpha mode of the protocol, with what kokeWM takes it as: all three are offered.
pub(crate) const ALPHA_MODES: [(surface::AlphaMode, AlphaMode); 3] = [
    (
        surface::AlphaMode::PremultipliedElectrical,
        AlphaMode::PremultipliedElectrical,
    ),
    (
        surface::AlphaMode::PremultipliedOptical,
        AlphaMode::PremultipliedOptical,
    ),
    (surface::AlphaMode::Straight, AlphaMode::Straight),
];

const fn model(coefficients: YcbcrCoefficients, range: YcbcrRange) -> Option<YcbcrModel> {
    Some(YcbcrModel::new(coefficients, range))
}

/// Every pair of matrix coefficients and range of the protocol, with what kokeWM decodes it
/// as: none for a pair it does not offer (the identity in limited range, and the matrices
/// the YUV path does not decode: FCC, SMPTE 240, BT.2020 constant luminance, ICtCp).
pub(crate) const COEFFICIENTS_AND_RANGES: [(Coefficients, Range, Option<YcbcrModel>); 16] = {
    use Coefficients as C;
    use Range as R;
    use YcbcrCoefficients as Y;
    use YcbcrRange as YR;
    [
        (C::Identity, R::Full, model(Y::Identity, YR::Full)),
        (C::Identity, R::Limited, None),
        (C::Bt709, R::Full, model(Y::Bt709, YR::Full)),
        (C::Bt709, R::Limited, model(Y::Bt709, YR::Limited)),
        (C::Fcc, R::Full, None),
        (C::Fcc, R::Limited, None),
        (C::Bt601, R::Full, model(Y::Bt601, YR::Full)),
        (C::Bt601, R::Limited, model(Y::Bt601, YR::Limited)),
        (C::Smpte240, R::Full, None),
        (C::Smpte240, R::Limited, None),
        (C::Bt2020, R::Full, model(Y::Bt2020, YR::Full)),
        (C::Bt2020, R::Limited, model(Y::Bt2020, YR::Limited)),
        (C::Bt2020Cl, R::Full, None),
        (C::Bt2020Cl, R::Limited, None),
        (C::Ictcp, R::Full, None),
        (C::Ictcp, R::Limited, None),
    ]
};

/// Every chroma location of the protocol, with H.273's: all six are taken.
pub(crate) const CHROMA_LOCATIONS: [(surface::ChromaLocation, ChromaLocation); 6] = [
    (surface::ChromaLocation::Type0, ChromaLocation::Type0),
    (surface::ChromaLocation::Type1, ChromaLocation::Type1),
    (surface::ChromaLocation::Type2, ChromaLocation::Type2),
    (surface::ChromaLocation::Type3, ChromaLocation::Type3),
    (surface::ChromaLocation::Type4, ChromaLocation::Type4),
    (surface::ChromaLocation::Type5, ChromaLocation::Type5),
];

/// Tells `manager` the offers, then `done`, as it is created (CR:75-114).
pub(crate) fn send(manager: &WpColorRepresentationManagerV1) {
    for (mode, _) in ALPHA_MODES {
        manager.supported_alpha_mode(mode);
    }
    for (coefficients, range, model) in COEFFICIENTS_AND_RANGES {
        if model.is_some() {
            manager.supported_coefficients_and_ranges(coefficients, range);
        }
    }
    manager.done();
}

/// The alpha mode `set_alpha_mode` takes for `value`; none (the `alpha_mode` error) for a
/// value it was not offered, a value outside the enum among them.
pub(crate) fn alpha_mode(value: WEnum<surface::AlphaMode>) -> Option<AlphaMode> {
    let WEnum::Value(value) = value else {
        return None;
    };
    ALPHA_MODES
        .iter()
        .find(|(wire, _)| *wire == value)
        .map(|&(_, mode)| mode)
}

/// What `set_coefficients_and_range` takes for `coefficients` and `range`; none (the
/// `coefficients` error) for a pair it was not offered, values outside the enums among them.
pub(crate) fn coefficients_and_range(
    coefficients: WEnum<Coefficients>,
    range: WEnum<Range>,
) -> Option<YcbcrModel> {
    let (WEnum::Value(coefficients), WEnum::Value(range)) = (coefficients, range) else {
        return None;
    };
    COEFFICIENTS_AND_RANGES
        .iter()
        .find(|(c, r, _)| *c == coefficients && *r == range)
        .and_then(|&(_, _, model)| model)
}

/// The chroma location `set_chroma_location` takes for `value`; none (the `chroma_location`
/// error) for a value outside the enum.
pub(crate) fn chroma_location(value: WEnum<surface::ChromaLocation>) -> Option<ChromaLocation> {
    let WEnum::Value(value) = value else {
        return None;
    };
    CHROMA_LOCATIONS
        .iter()
        .find(|(wire, _)| *wire == value)
        .map(|&(_, location)| location)
}

#[cfg(test)]
mod tests;
