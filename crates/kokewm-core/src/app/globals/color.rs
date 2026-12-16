// SPDX-License-Identifier: GPL-3.0-or-later
//! What clients' surfaces hold in color: wp_color_manager_v1 and
//! wp_color_representation_manager_v1 (kokeWM's own `protocols::color_management` and
//! `protocols::color_representation`), offered to every client, sandboxed ones too (ADR-029
//! decision 20: they hand out no privileged information). What kokeWM can show is decided
//! here: scRGB in half floats is in (m5b-plan 12 の 8, J-286; 2.3 may cut it, and then no
//! version offers `windows_scrgb`).
//! Target volumes beyond the primaries' are offered since they are drawn right (CP-M5b-1,
//! J-2535: Mesa's WSI needs the feature for `EXTENDED_SRGB_LINEAR`; CP-M5b-3's fix batch
//! drew half floats outside the range through the decode, a window's layer and the
//! adaptation).

#[cfg(all(test, feature = "testkit"))]
mod tests;

use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::GlobalId;

use crate::app::State;
use crate::protocols::color_management::{self, ColorSupport};
use crate::protocols::color_representation;

/// What kokeWM can show of what clients describe.
const SUPPORT: ColorSupport = ColorSupport {
    windows_scrgb: true,
    // CP-M5b-1 (J-2535): true once FP16's capability check and the tests of values outside
    // the primaries' range through K4, D4 and W1's stages are in: K4's L0, D4's L3 and
    // koke-render's L3 of half floats outside the range decoded and adapted directly and
    // through a window's layer (CP-M5b-3's J1-2 / J3-3).
    extended_target_volume: true,
};

pub(crate) struct ColorGlobals {
    _manager: GlobalId,
    _representation: GlobalId,
}

impl ColorGlobals {
    pub(super) fn new(display: &DisplayHandle) -> Self {
        Self {
            _manager: color_management::create_global::<State>(display, SUPPORT),
            _representation: color_representation::create_global::<State>(display),
        }
    }
}
