// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokeWM offers of color-management-v1 at each version of `wp_color_manager_v1`
//! (m5b-plan 4.4, m5b-tables 1.2 and 1.3; ADR-029 decision 14): the render intents,
//! features, named transfer functions and named primaries a manager bound at a version is
//! told, and which events tell an image description's identity to its objects (they take
//! the manager's version). Every value of the protocol's enums has a row, offered or not.
//!
//! The protocol's XML is the source of truth: the tests read the fetched copy and fail when
//! a version is offered a value before its `since` or from its `deprecated-since`, or a
//! feature before the `since` of the request it allows (the feature enum has no `since`).
//!
//! Y0c (CP-M5b-1, J-2536): Mesa's WSI binds version 1 and finds what HDR10 needs in its
//! column; only `extended_target_volume` was missing, which [`ColorSupport`] now decides.

use wayland_protocols::wp::color_management::v1::server::wp_color_manager_v1::{
    Feature, Primaries, RenderIntent, TransferFunction, WpColorManagerV1,
};

/// The version of the global: the newest the XML defines.
pub(crate) const VERSION: u32 = 3;

/// What kokeWM can show of what the protocol lets a client describe, whatever the version.
/// The application layer decides it; the tables below follow it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ColorSupport {
    /// scRGB in half floats (m5b-plan 12 の 8): without it, no version offers the
    /// `windows_scrgb` feature.
    pub(crate) windows_scrgb: bool,
    /// Target volumes beyond the primaries' drawn right: half floats and values outside the
    /// primaries' range through decode, adaptation and the layers (CP-M5b-1, J-2535). With
    /// it, every version offers `extended_target_volume`, which Mesa's WSI needs for
    /// `EXTENDED_SRGB_LINEAR`; never without `set_mastering_display_primaries` (CM:161-162).
    pub(crate) extended_target_volume: bool,
}

/// At which versions a value is offered.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Offer {
    /// At none.
    Never,
    /// At every version.
    Always,
    /// From this version on.
    Since(u32),
    /// Below this version only.
    Before(u32),
}

impl Offer {
    /// Whether a manager bound at `version` is offered the value.
    pub(crate) fn at(self, version: u32) -> bool {
        match self {
            Self::Never => false,
            Self::Always => true,
            Self::Since(since) => version >= since,
            Self::Before(until) => version < until,
        }
    }
}

/// The render intents: perceptual only (m5b-plan 3 の 3; the protocol requires it,
/// CM:113-114).
pub(crate) const INTENTS: [(RenderIntent, Offer); 6] = [
    (RenderIntent::Perceptual, Offer::Always),
    (RenderIntent::Relative, Offer::Never),
    (RenderIntent::Saturation, Offer::Never),
    (RenderIntent::Absolute, Offer::Never),
    (RenderIntent::RelativeBpc, Offer::Never),
    (RenderIntent::AbsoluteNoAdaptation, Offer::Never),
];

/// The features, as `support` allows them. No ICC (m5b-plan 3 の 3); no powers of a
/// transfer function (not known to be drawn right: m5b-plan 4.4); target volumes beyond the
/// primaries' with their support only (`set_mastering_display_primaries`, which they extend,
/// is always offered); `windows_bt2100` from version 3, whose request it allows.
pub(crate) fn features(support: ColorSupport) -> [(Feature, Offer); 9] {
    [
        (Feature::IccV2V4, Offer::Never),
        (Feature::Parametric, Offer::Always),
        (Feature::SetPrimaries, Offer::Always),
        (Feature::SetTfPower, Offer::Never),
        (Feature::SetLuminances, Offer::Always),
        (Feature::SetMasteringDisplayPrimaries, Offer::Always),
        (
            Feature::ExtendedTargetVolume,
            if support.extended_target_volume {
                Offer::Always
            } else {
                Offer::Never
            },
        ),
        (
            Feature::WindowsScrgb,
            if support.windows_scrgb {
                Offer::Always
            } else {
                Offer::Never
            },
        ),
        (Feature::WindowsBt2100, Offer::Since(3)),
    ]
}

/// The named transfer functions: those of the design (§6.6), `srgb` to version 1 clients
/// only (deprecated since 2: m5b-plan 12 の 13) and `compound_power_2_4`, which replaces
/// it, from version 2.
pub(crate) const TRANSFER_FUNCTIONS: [(TransferFunction, Offer); 14] = [
    (TransferFunction::Bt1886, Offer::Always),
    (TransferFunction::Gamma22, Offer::Always),
    (TransferFunction::Gamma28, Offer::Never),
    (TransferFunction::St240, Offer::Never),
    (TransferFunction::ExtLinear, Offer::Always),
    (TransferFunction::Log100, Offer::Never),
    (TransferFunction::Log316, Offer::Never),
    (TransferFunction::Xvycc, Offer::Never),
    (TransferFunction::Srgb, Offer::Before(2)),
    (TransferFunction::ExtSrgb, Offer::Never),
    (TransferFunction::St2084Pq, Offer::Always),
    (TransferFunction::St428, Offer::Never),
    (TransferFunction::Hlg, Offer::Never),
    (TransferFunction::CompoundPower24, Offer::Since(2)),
];

/// The named primaries (m5b-plan 3 の 6): the others a client can give as chromaticities
/// (`set_primaries`).
pub(crate) const PRIMARIES: [(Primaries, Offer); 10] = [
    (Primaries::Srgb, Offer::Always),
    (Primaries::PalM, Offer::Never),
    (Primaries::Pal, Offer::Never),
    (Primaries::Ntsc, Offer::Never),
    (Primaries::GenericFilm, Offer::Never),
    (Primaries::Bt2020, Offer::Always),
    (Primaries::Cie1931Xyz, Offer::Never),
    (Primaries::DciP3, Offer::Always),
    (Primaries::DisplayP3, Offer::Always),
    (Primaries::AdobeRgb, Offer::Never),
];

/// What a manager bound at one version is told when it is bound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Advertisement {
    intents: Vec<RenderIntent>,
    features: Vec<Feature>,
    transfer_functions: Vec<TransferFunction>,
    primaries: Vec<Primaries>,
}

impl Advertisement {
    /// What a manager bound at `version` is offered, with `support`.
    pub(crate) fn new(support: ColorSupport, version: u32) -> Self {
        fn offered<T: Copy>(table: &[(T, Offer)], version: u32) -> Vec<T> {
            table
                .iter()
                .filter(|(_, offer)| offer.at(version))
                .map(|&(value, _)| value)
                .collect()
        }
        Self {
            intents: offered(&INTENTS, version),
            features: offered(&features(support), version),
            transfer_functions: offered(&TRANSFER_FUNCTIONS, version),
            primaries: offered(&PRIMARIES, version),
        }
    }

    /// Whether `feature` is offered: a request it allows is an `unsupported_feature` error
    /// otherwise.
    pub(crate) fn offers_feature(&self, feature: Feature) -> bool {
        self.features.contains(&feature)
    }

    /// Whether `intent` is offered: a surface may be set to it.
    pub(crate) fn offers_intent(&self, intent: RenderIntent) -> bool {
        self.intents.contains(&intent)
    }

    /// Whether `tf` is offered: a parametric creator may be set to it (`invalid_tf`
    /// otherwise).
    pub(crate) fn offers_tf(&self, tf: TransferFunction) -> bool {
        self.transfer_functions.contains(&tf)
    }

    /// Whether `primaries` are offered: a parametric creator may be set to them
    /// (`invalid_primaries_named` otherwise).
    pub(crate) fn offers_primaries(&self, primaries: Primaries) -> bool {
        self.primaries.contains(&primaries)
    }

    /// Tells `manager` the offers, then `done`.
    pub(crate) fn send(&self, manager: &WpColorManagerV1) {
        for &intent in &self.intents {
            manager.supported_intent(intent);
        }
        for &feature in &self.features {
            manager.supported_feature(feature);
        }
        for &tf in &self.transfer_functions {
            manager.supported_tf_named(tf);
        }
        for &primaries in &self.primaries {
            manager.supported_primaries_named(primaries);
        }
        manager.done();
    }
}

/// How the events of an object of a version tell an image description's identity
/// (m5b-tables 1.3 and 1.5): `ready` and `preferred_changed` with 32 bits, or `ready2` and
/// `preferred_changed2` with 64.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum IdentityEvents {
    /// `ready` and `preferred_changed`, of 32 bits (version 1).
    Narrow,
    /// `ready2` and `preferred_changed2`, of 64 bits (from version 2).
    Wide,
}

impl IdentityEvents {
    /// The events of an object of `version`.
    pub(crate) fn of(version: u32) -> Self {
        if version >= 2 {
            Self::Wide
        } else {
            Self::Narrow
        }
    }
}

#[cfg(test)]
mod tests;
