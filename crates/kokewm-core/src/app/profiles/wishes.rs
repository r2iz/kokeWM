// SPDX-License-Identifier: GPL-3.0-or-later
//! What the app wants of the monitors while it runs (m2-plan 3.23, O2b): the profiles of the
//! configuration directory's `outputs.toml`, under the session's own changes (its command
//! line, and what the start had to give up), under the changes made while running, which
//! win until kokeWM ends. A reload of the file takes its new profiles and keeps every change;
//! a save writes a monitor's runtime changes into its profile of the file. The monitors
//! powered off while running (O3, O5) stay off while any reason to be off holds them (the
//! reasons of `app::power`'s [`PowerHold`]: m6-plan 3.24), and a color the backend could
//! not change is kept (O8); neither is ever saved. A monitor's VRR mode is
//! wanted the same way, but asks nothing of the heads' configuration (`vrr_mode`). The runtime changes and the
//! power follow a monitor with a serial to another connector, as its profile does; the
//! session's changes stay with their connectors.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::file::{self, ProfilesError};
use super::{OutputSettings, Overrides, Profiles, left_behind, resolve};
use crate::app::power::{PowerAsk, PowerHold};
use crate::output::configure::{
    ColorOverrides, DesiredColor, DesiredOutput, DesiredOutputs, Head, HeadIdentity, Power,
};
use crate::output::vrr::VrrMode;
use koke_timing::FlickerPolicyMode;

/// Resolved per-output opt-in VRR pacing controls (all off by default).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OutputPacingSettings {
    pub(crate) limiter: bool,
    pub(crate) max_fps_mhz: Option<u32>,
    pub(crate) headroom_mhz: Option<u32>,
    pub(crate) lfc_compensation: bool,
    pub(crate) flicker: FlickerPolicyMode,
}

/// The layers of what the app wants of the monitors, from the bottom: the saved profiles,
/// the session's changes, the runtime changes; and why monitors are powered off.
#[derive(Clone, Debug, Default)]
pub(crate) struct OutputWishes {
    /// Where `outputs.toml` is read from and saved to, if anywhere.
    dir: Option<PathBuf>,
    saved: Profiles,
    session: Overrides,
    runtime: Overrides,
    automatic: BTreeMap<HeadIdentity, AutomaticHdr>,
    /// The monitors powered off while running, each with its reasons (none is not kept).
    holds: BTreeMap<HeadIdentity, PowerHold>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum AutomaticHdr {
    Requested,
    RestoringSdr(ColorOverrides),
}

impl OutputWishes {
    /// The wishes of a session started on `saved` (read from `dir`) with `session`'s
    /// changes, and no runtime change yet.
    pub(crate) fn new(dir: Option<PathBuf>, saved: Profiles, session: Overrides) -> Self {
        Self {
            dir,
            saved,
            session,
            runtime: Overrides::default(),
            automatic: BTreeMap::new(),
            holds: BTreeMap::new(),
        }
    }

    /// What the app wants of `heads` ([`resolve`]), those of the monitors a reason holds off
    /// [`Power::Off`].
    pub(crate) fn desired(&self, heads: &[Head]) -> DesiredOutputs {
        let mut overrides = self.runtime.over(&self.session);
        for id in self.automatic.keys() {
            if self.owns_hdr(id) {
                overrides.change(
                    id,
                    OutputSettings {
                        hdr: Some(true),
                        ..Default::default()
                    },
                );
            }
        }
        let mut desired = resolve(heads, &self.saved, &overrides);
        for head in heads {
            if let Some(&output) = desired.get(head.id) {
                let power = self.hold(&head.identity).power();
                desired.set(head.id, DesiredOutput { power, ..output });
            }
        }
        desired
    }

    /// Whether `outputs.toml` turns the monitor of `identity` on by name
    /// ([`Profiles::claims`]).
    pub(crate) fn claims(&self, identity: &HeadIdentity) -> bool {
        self.saved.claims(identity)
    }

    /// Whether the monitor of `identity` is wanted off (disabled, not merely powered off).
    pub(crate) fn leaves_off(&self, identity: &HeadIdentity) -> bool {
        [&self.runtime, &self.session]
            .into_iter()
            .find_map(|layer| layer.get(identity)?.enabled)
            .map_or_else(|| self.saved.leaves_off(identity), |enabled| !enabled)
    }

    /// How the VRR of the monitor of `identity` runs (m5a-tables 4.1): the runtime change's
    /// mode, else the session's, else its profile's, else on demand.
    pub(crate) fn vrr_mode(&self, identity: &HeadIdentity) -> VrrMode {
        [&self.runtime, &self.session]
            .into_iter()
            .find_map(|layer| layer.get(identity)?.vrr)
            .or_else(|| self.saved.for_head(identity)?.vrr)
            .unwrap_or_default()
    }

    /// Resolved per-output opt-in VRR pacing settings for `identity` (runtime > session >
    /// saved > all off).
    pub(crate) fn vrr_pacing(&self, identity: &HeadIdentity) -> OutputPacingSettings {
        let settings = self
            .runtime
            .get(identity)
            .unwrap_or_default()
            .over(self.session.get(identity).unwrap_or_default())
            .over(self.saved.for_head(identity).unwrap_or_default());
        OutputPacingSettings {
            limiter: settings.vrr_limiter.unwrap_or_default(),
            max_fps_mhz: settings.vrr_max_fps_mhz,
            headroom_mhz: settings.vrr_headroom_mhz,
            lfc_compensation: settings.vrr_lfc_compensation.unwrap_or_default(),
            flicker: settings.vrr_flicker.unwrap_or_default(),
        }
    }

    /// These wishes with the runtime change of what `settings` sets of the monitor of
    /// `identity` (the rest of an earlier change of it kept).
    pub(crate) fn changed(&self, identity: &HeadIdentity, settings: OutputSettings) -> Self {
        let mut changed = self.clone();
        changed.runtime.change(identity, settings);
        if settings.hdr.is_some() {
            changed.automatic.remove(identity);
        }
        changed
    }

    /// These wishes with the runtime changes of `changes` (each what its settings set of the
    /// monitor of its identity), one after the other: a later change of a monitor over an
    /// earlier one, field by field. One candidate over several heads (m6-plan 3.18), which
    /// becomes what is wanted only once taken.
    pub(crate) fn changed_many(&self, changes: &[(HeadIdentity, OutputSettings)]) -> Self {
        let mut changed = self.clone();
        for (identity, settings) in changes {
            changed.runtime.change(identity, *settings);
            if settings.hdr.is_some() {
                changed.automatic.remove(identity);
            }
        }
        changed
    }

    /// These wishes with `ask` of the monitor of `identity`: the reasons it is held off
    /// after it ([`PowerHold::asked`]), its other wishes kept.
    pub(crate) fn powered(&self, identity: &HeadIdentity, ask: PowerAsk) -> Self {
        let held = self.hold(identity).asked(ask);
        self.with_hold(identity, held)
    }

    /// These wishes with the monitor of `identity` wanted `shown`, the power it shows, which
    /// the backend could not change ([`PowerHold::after_refused`]). `asked` is the last on
    /// asked of it and the wishes before that ask, when an ask led to the refused step: on
    /// with no reason left; off after the input's wake or the sleep's end held off for the
    /// reasons before it (so that it is asked again); else off with the reasons it has, as if
    /// asked off from outside if none (so that only an explicit on asks it again).
    pub(crate) fn kept_power(
        &self,
        identity: &HeadIdentity,
        shown: Power,
        asked: Option<(PowerAsk, &Self)>,
    ) -> Self {
        let asked = asked.map(|(ask, before)| (ask, before.hold(identity)));
        let held = self.hold(identity).after_refused(asked, shown);
        self.with_hold(identity, held)
    }

    fn hold(&self, identity: &HeadIdentity) -> PowerHold {
        self.holds.get(identity).copied().unwrap_or_default()
    }

    fn with_hold(&self, identity: &HeadIdentity, held: PowerHold) -> Self {
        let mut powered = self.clone();
        if held.is_held() {
            powered.holds.insert(identity.clone(), held);
        } else {
            powered.holds.remove(identity);
        }
        powered
    }

    /// These wishes with the runtime changes and the power of each monitor with a serial
    /// that moved to another connector following it there, as its profile does; called as
    /// the `connected` heads change. A monitor is followed once the head it left went, and
    /// one whose make, model and serial another connected head shows too is not (twins are
    /// told apart by their connectors; once one of them went, its changes go to the other
    /// if that has none of its own, as a move would). The session's changes stay with their
    /// connectors.
    pub(crate) fn followed(&self, connected: &[Head]) -> Self {
        let mut followed = self.clone();
        followed
            .automatic
            .retain(|id, _| connected.iter().any(|head| head.identity == *id));
        for head in connected {
            let to = &head.identity;
            if let Some(from) = left_behind(to, connected, self.runtime.monitors()) {
                followed.runtime.moved(from, to.clone());
            }
            if let Some(from) = left_behind(to, connected, self.holds.keys())
                && let Some(held) = followed.holds.remove(from)
            {
                followed.holds.insert(to.clone(), held);
            }
        }
        followed
    }

    /// Retry an unsupported SDR depth without taking ownership of the HDR switch.
    pub(crate) fn without_sdr10(&self, identity: &HeadIdentity) -> Self {
        let mut kept = self.clone();
        kept.session.change(
            identity,
            OutputSettings {
                sdr_10bit: Some(false),
                ..Default::default()
            },
        );
        if let Some(mut asked) = kept.runtime.get(identity) {
            asked.sdr_10bit = None;
            kept.runtime.set(identity.clone(), asked);
        }
        kept
    }

    /// These wishes with the monitor of `identity` kept in the color it shows,
    /// which the backend could not change (O8: KMS refused the other, or a switch
    /// to it rolled back). It is the session's (the start's own fallbacks): wanted over the
    /// profile until kokeWM ends, never saved, and the runtime change that asked for the
    /// other color is dropped, so that only asking for a color again wins over it.
    pub(crate) fn kept_color(&self, identity: &HeadIdentity, shown: DesiredColor) -> Self {
        let hdr = matches!(shown, DesiredColor::Hdr(_));
        let mut kept = self.clone();
        if kept.automatic.remove(identity).is_some() {
            if hdr {
                kept.automatic
                    .insert(identity.clone(), AutomaticHdr::Requested);
            }
            return kept;
        }
        if shown == DesiredColor::Sdr && self.allows_auto_hdr(identity) {
            return self.without_sdr10(identity);
        }
        let overrides = match shown {
            DesiredColor::Hdr(overrides) => overrides,
            _ => ColorOverrides::default(),
        };
        let color = OutputSettings {
            hdr: Some(hdr),
            sdr_white: overrides.reference_white,
            peak: overrides.peak,
            min: overrides.min,
            sdr_10bit: (!hdr).then_some(shown == DesiredColor::Sdr10),
            ..OutputSettings::default()
        };
        kept.session.change(identity, color);
        if let Some(mut asked) = kept.runtime.get(identity) {
            asked.hdr = None;
            if hdr {
                asked.sdr_white = None;
                asked.peak = None;
                asked.min = None;
            } else {
                asked.sdr_10bit = None;
            }
            kept.runtime.set(identity.clone(), asked);
        }
        kept
    }

    /// Changes what `settings` sets of the session's wish for the monitor of `identity`,
    /// under the runtime changes (the start's own fallbacks).
    pub(crate) fn change_session(&mut self, identity: &HeadIdentity, settings: OutputSettings) {
        self.session.change(identity, settings);
    }

    /// These wishes with the profiles `outputs.toml` holds now, every change kept. `None`
    /// without a directory or without the file (the wishes then stay as they are).
    pub(crate) fn reloaded(&self) -> Result<Option<Self>, ProfilesError> {
        let Some(dir) = &self.dir else {
            return Ok(None);
        };
        Ok(file::load(dir)?.map(|saved| {
            let mut next = Self {
                saved,
                ..self.clone()
            };
            next.automatic = self
                .automatic
                .iter()
                .filter(|(id, _)| next.allows_auto_hdr(id))
                .map(|(id, state)| (id.clone(), *state))
                .collect();
            next
        }))
    }

    /// Writes the runtime changes of the monitor of `identity` into its profile of
    /// `outputs.toml` as the file is now (a new profile for a monitor without one), keeping
    /// the rest of that profile and the other profiles. The session's changes are not
    /// written, and what is wanted stays as it is. Refused without a directory, and for a
    /// file that cannot be read, which is left as it is.
    pub(crate) fn save(
        &self,
        identity: &HeadIdentity,
        connected: &[Head],
    ) -> Result<(), ProfilesError> {
        let dir = self.dir.as_deref().ok_or(ProfilesError::NoDirectory)?;
        let mut profiles = file::load(dir)?.unwrap_or_default();
        let settings = self.runtime.get(identity).unwrap_or_default();
        profiles.merge(identity, settings, connected);
        file::save(dir, &profiles)
    }
}

impl OutputWishes {
    pub(crate) fn blue_noise(&self, id: &HeadIdentity) -> bool {
        self.saved
            .for_head(id)
            .and_then(|s| s.blue_noise)
            .unwrap_or_default()
    }

    /// Whether the monitor of `id` opts in to atomic async page flips (default false).
    pub(crate) fn allows_tearing(&self, id: &HeadIdentity) -> bool {
        [&self.runtime, &self.session]
            .into_iter()
            .find_map(|layer| layer.get(id)?.tearing)
            .or_else(|| self.saved.for_head(id)?.tearing)
            .unwrap_or(false)
    }

    pub(crate) fn allows_auto_hdr(&self, id: &HeadIdentity) -> bool {
        self.saved
            .for_head(id)
            .is_some_and(|s| s.auto_hdr == Some(true) && s.hdr != Some(true))
            && [&self.runtime, &self.session]
                .iter()
                .all(|layer| layer.get(id).is_none_or(|s| s.hdr.is_none()))
    }

    pub(crate) fn owns_hdr(&self, id: &HeadIdentity) -> bool {
        self.automatic.get(id) == Some(&AutomaticHdr::Requested) && self.allows_auto_hdr(id)
    }

    /// The HDR settings the driver returns to if the pending SDR switch rolls back.
    pub(crate) fn restoring_from(&self, id: &HeadIdentity) -> Option<ColorOverrides> {
        match self.automatic.get(id) {
            Some(AutomaticHdr::RestoringSdr(previous)) => Some(*previous),
            _ => None,
        }
    }

    pub(crate) fn forget_auto_hdr(&mut self, id: &HeadIdentity) {
        self.automatic.remove(id);
    }

    pub(crate) fn request_auto_hdr(&self, id: &HeadIdentity) -> Self {
        let mut wishes = self.clone();
        if self.allows_auto_hdr(id) {
            wishes.automatic.insert(id.clone(), AutomaticHdr::Requested);
        }
        wishes
    }

    pub(crate) fn restore_sdr(&self, id: &HeadIdentity, previous: ColorOverrides) -> Self {
        let mut wishes = self.clone();
        if self.owns_hdr(id) {
            wishes
                .automatic
                .insert(id.clone(), AutomaticHdr::RestoringSdr(previous));
        }
        wishes
    }
}
