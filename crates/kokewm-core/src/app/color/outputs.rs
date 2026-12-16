// SPDX-License-Identifier: GPL-3.0-or-later
//! The outputs' colors (m5b-plan Q4, 4.3; ADR-029 decisions 34 and 36): the three colors of
//! an output and the epoch of the one its frames are drawn in ([`OutputColorStates`],
//! [`OutputColorEpoch`]), the image description an output shows ([`output_description`],
//! m5b-tables 1.4), and the records of the ledger the outputs are advertised with to
//! color-management-v1 clients, with the clients' objects that follow them
//! ([`OutputColors`]).
//!
//! An output is drawn in its applied color and advertised in its presented one: a new color
//! gets a new drawing epoch before its first frame is drawn (the output's render state draws
//! at it, `OutputRenderState::set_color`), and is advertised once a frame of that epoch was
//! shown (CP-M5b-0 D-4, J-2355). A rollback draws the old color in a new
//! epoch and advertises nothing new, since the presented color never changed.

#[cfg(test)]
mod tests;
#[cfg(all(test, feature = "testkit"))]
mod wire_tests;

use std::collections::BTreeMap;

use koke_color::{
    DisplayLuminance, ImageDescription, Luminances, MasteringLuminance, NamedPrimaries, Nits,
    OutputColor, ParametricParams, Primaries, PrimariesParam, Tf,
};
use smithay::reexports::wayland_server::Resource;
use wayland_protocols::wp::color_management::v1::server::wp_color_management_output_v1::WpColorManagementOutputV1;

use super::descriptions::DescriptionRef;
use crate::app::State;
use crate::app::tty::color::DEFAULT_REFERENCE_WHITE;
use crate::input::OutputId;
pub(crate) use crate::output::OutputColorEpoch;
use crate::protocols::color_management::description_changed;

/// The three colors of one output (m5b-plan 4.3, ADR-029 decision 34): the one it is to show
/// (`desired`), the one its frames are drawn in (`applied`: its connector, scanout and encode
/// are set for it) with the epoch of that drawing, and the one its screen shows
/// (`presented`: a frame of the applied color's epoch was shown), which alone is
/// advertised.
#[derive(Clone, Debug)]
pub(crate) struct OutputColorStates<C> {
    desired: C,
    applied: C,
    epoch: OutputColorEpoch,
    presented: C,
}

impl<C: Copy + PartialEq> OutputColorStates<C> {
    /// An output that shows `shown`: desired, applied and presented.
    pub(crate) fn new(shown: C) -> Self {
        Self {
            desired: shown,
            applied: shown,
            epoch: OutputColorEpoch::default(),
            presented: shown,
        }
    }

    /// What the output is to show.
    pub(crate) fn desired(&self) -> &C {
        &self.desired
    }

    /// What the output's frames are drawn in.
    pub(crate) fn applied(&self) -> &C {
        &self.applied
    }

    /// The epoch the output's frames are drawn at now.
    pub(crate) fn epoch(&self) -> OutputColorEpoch {
        self.epoch
    }

    /// What the output's screen shows.
    pub(crate) fn presented(&self) -> &C {
        &self.presented
    }

    /// The output is to show `color`.
    pub(crate) fn desire(&mut self, color: C) {
        self.desired = color;
    }

    /// The output's frames are drawn in `color` from now on: a new epoch if it is not the
    /// color they are drawn in already (a rollback to the presented color too). Returns the
    /// epoch of the frames drawn from now on.
    pub(crate) fn apply(&mut self, color: C) -> OutputColorEpoch {
        if color != self.applied {
            self.applied = color;
            self.epoch = self.epoch.next();
        }
        self.epoch
    }

    /// A frame drawn at `epoch` was shown: if it is of the epoch the frames are drawn at
    /// now, the applied color is presented. Returns the presented color if that changed it
    /// (a frame of an older epoch changes nothing: what it showed is no longer drawn).
    pub(crate) fn shown(&mut self, epoch: OutputColorEpoch) -> Option<C> {
        if epoch != self.epoch || self.presented == self.applied {
            return None;
        }
        self.presented = self.applied;
        Some(self.presented)
    }
}

/// The image description of an output that shows `color` on a display whose primaries are
/// `display` (m5b-tables 1.4, ADR-029 decision 34; the target volume is the display's):
///
/// - SDR: gamma22 on sRGB's primaries, 0.2 cd/m² black and the maximum and the reference
///   white at [`DEFAULT_REFERENCE_WHITE`] (m5b-plan 4.3's inference), the target luminance
///   the same range.
/// - HDR10: st2084_pq on BT.2020's, 0 / 10000 / SDR white (the inverse of the PQ encode in
///   reading B, J-2347); the target luminance the display's minimum and peak, max_cll its
///   peak and max_fall its frame average (after the overrides and ADR-008's clamp). A
///   minimum that is not below the peak (an EDID that says so) is taken as 0.
pub(crate) fn output_description(color: &OutputColor, display: Primaries) -> ImageDescription {
    let nits = |cd: f64| Nits::new(cd).expect("the outputs' luminances are luminances");
    let target = Some([
        display.red(),
        display.green(),
        display.blue(),
        display.white(),
    ]);
    let params = match *color {
        // A tone-mapped capture is never an output's own color; its image is SDR.
        OutputColor::Sdr | OutputColor::SdrToneMapped { .. } => {
            let (black, white) = (nits(SDR_BLACK), nits(DEFAULT_REFERENCE_WHITE));
            ParametricParams {
                tf: Some(Tf::Gamma22),
                primaries: Some(PrimariesParam::Named(NamedPrimaries::Srgb)),
                luminances: Luminances::new(black, white, white).ok(),
                mastering_primaries: target,
                mastering_luminance: MasteringLuminance::new(black, white).ok(),
                ..ParametricParams::default()
            }
        }
        OutputColor::Hdr10 {
            reference_white,
            display:
                DisplayLuminance {
                    peak,
                    max_frame_average,
                    min,
                },
        } => ParametricParams {
            tf: Some(Tf::St2084Pq),
            primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
            luminances: Luminances::new(nits(0.0), nits(PQ_PEAK), reference_white).ok(),
            mastering_primaries: target,
            mastering_luminance: MasteringLuminance::new(min, peak)
                .or_else(|_| MasteringLuminance::new(nits(0.0), peak))
                .ok(),
            max_cll: Some(peak),
            max_fall: Some(max_frame_average),
            ..ParametricParams::default()
        },
    };
    ImageDescription::parametric(params)
        .expect("an output's color and its display's checked primaries make a description")
}

/// The black of an SDR output's description, in cd/m² (m5b-tables 1.4: the default black
/// of gamma22, CM:1214-1229).
const SDR_BLACK: f64 = 0.2;

/// PQ's largest luminance, in cd/m²: the maximum of `set_luminances` is not used with
/// st2084_pq (the minimum + 10000), and is sent as 10000.
const PQ_PEAK: f64 = 10_000.0;

/// The records the outputs are advertised with, and the `wp_color_management_output_v1`
/// objects that follow each output (m5b-plan Q4). The records are of the ledger
/// (`descriptions`), so an output's description has the identity a client's equal one has
/// while both live.
#[derive(Debug, Default)]
pub(crate) struct OutputColors {
    outputs: BTreeMap<OutputId, Advertised>,
}

/// What one output is advertised with.
#[derive(Debug)]
struct Advertised {
    record: DescriptionRef,
    /// The objects of it that follow it; a destroyed one is let go as it goes (and, should
    /// its destruction be missed, as the output changes and as another follows it).
    followers: Vec<WpColorManagementOutputV1>,
}

impl OutputColors {
    /// Output `id` is advertised with `record` from now on: its followers are told it
    /// changed (each `image_description_changed`, then one `wl_output.done` per
    /// `wl_output`), unless it is the record it has. A new output starts with it.
    pub(crate) fn presented(&mut self, id: OutputId, record: DescriptionRef) {
        match self.outputs.get_mut(&id) {
            Some(advertised) => {
                if advertised.record.wide_identity() == record.wide_identity() {
                    return;
                }
                advertised.record = record;
                advertised.followers.retain(|object| object.is_alive());
                description_changed(&advertised.followers);
            }
            None => {
                self.outputs.insert(
                    id,
                    Advertised {
                        record,
                        followers: Vec::new(),
                    },
                );
            }
        }
    }

    /// Output `id` is gone: its objects are inert from now on.
    pub(crate) fn remove(&mut self, id: OutputId) {
        self.outputs.remove(&id);
    }

    /// The record output `id` is advertised with, if it is.
    pub(crate) fn record(&self, id: OutputId) -> Option<&DescriptionRef> {
        self.outputs.get(&id).map(|a| &a.record)
    }

    /// `object` follows output `id`, if it is advertised. The destroyed followers are let go
    /// first, so that a client making and destroying objects keeps no more than it holds.
    pub(crate) fn follow(&mut self, id: OutputId, object: &WpColorManagementOutputV1) {
        if let Some(advertised) = self.outputs.get_mut(&id) {
            advertised.followers.retain(|object| object.is_alive());
            advertised.followers.push(object.clone());
        }
    }

    /// `object` went: no output's followers hold it any more (CP-M5b-2 I3-02).
    pub(crate) fn unfollow(&mut self, object: &WpColorManagementOutputV1) {
        for advertised in self.outputs.values_mut() {
            advertised.followers.retain(|follower| follower != object);
        }
    }

    /// How many objects follow output `id`.
    #[cfg(all(test, feature = "testkit"))]
    pub(crate) fn followers(&self, id: OutputId) -> usize {
        self.outputs.get(&id).map_or(0, |a| a.followers.len())
    }
}

impl State {
    /// Output `id`'s screen shows `description` now (the first frame of its color was shown,
    /// or it was just added): it is advertised from now on (m5b-plan Q4).
    pub(crate) fn output_color_presented(&mut self, id: OutputId, description: ImageDescription) {
        self.color.output_presented(id, description);
    }

    /// The description output `id` is advertised with (kokectl's `output NAME color`).
    pub(crate) fn output_color_description(&self, id: OutputId) -> Option<ImageDescription> {
        self.color.advertised_description(id)
    }
}
