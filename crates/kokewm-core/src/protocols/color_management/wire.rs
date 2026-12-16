// SPDX-License-Identifier: GPL-3.0-or-later
//! The protocol's names for koke-color's transfer functions and named primaries, both ways.
//! Only what kokeWM models has a koke-color name; whether a version offers it is the
//! advertisement's (`advertisement`).

use koke_color::{NamedPrimaries, Tf};
use wayland_protocols::wp::color_management::v1::server::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

/// The koke-color function of the protocol's `tf`, if kokeWM models it.
pub(super) fn tf_of(tf: TransferFunction) -> Option<Tf> {
    match tf {
        TransferFunction::Gamma22 => Some(Tf::Gamma22),
        TransferFunction::Srgb => Some(Tf::Srgb),
        TransferFunction::CompoundPower24 => Some(Tf::CompoundPower24),
        TransferFunction::Bt1886 => Some(Tf::Bt1886),
        TransferFunction::ExtLinear => Some(Tf::ExtLinear),
        TransferFunction::St2084Pq => Some(Tf::St2084Pq),
        _ => None,
    }
}

/// The protocol's name of `tf`.
pub(super) fn wire_tf(tf: Tf) -> TransferFunction {
    match tf {
        Tf::Gamma22 => TransferFunction::Gamma22,
        Tf::Srgb => TransferFunction::Srgb,
        Tf::CompoundPower24 => TransferFunction::CompoundPower24,
        Tf::Bt1886 => TransferFunction::Bt1886,
        Tf::ExtLinear => TransferFunction::ExtLinear,
        Tf::St2084Pq => TransferFunction::St2084Pq,
    }
}

/// The koke-color primaries of the protocol's `primaries`, if kokeWM names them.
pub(super) fn primaries_of(primaries: Primaries) -> Option<NamedPrimaries> {
    match primaries {
        Primaries::Srgb => Some(NamedPrimaries::Srgb),
        Primaries::Bt2020 => Some(NamedPrimaries::Bt2020),
        Primaries::DciP3 => Some(NamedPrimaries::DciP3),
        Primaries::DisplayP3 => Some(NamedPrimaries::DisplayP3),
        _ => None,
    }
}

/// The protocol's name of `primaries`.
pub(super) fn wire_primaries(primaries: NamedPrimaries) -> Primaries {
    match primaries {
        NamedPrimaries::Srgb => Primaries::Srgb,
        NamedPrimaries::Bt2020 => Primaries::Bt2020,
        NamedPrimaries::DciP3 => Primaries::DciP3,
        NamedPrimaries::DisplayP3 => Primaries::DisplayP3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each koke-color name goes to the protocol and back to itself.
    #[test]
    fn the_names_go_both_ways() {
        for tf in Tf::ALL {
            assert_eq!(tf_of(wire_tf(tf)), Some(tf), "{tf:?}");
        }
        for primaries in NamedPrimaries::ALL {
            assert_eq!(
                primaries_of(wire_primaries(primaries)),
                Some(primaries),
                "{primaries:?}"
            );
        }
    }
}
