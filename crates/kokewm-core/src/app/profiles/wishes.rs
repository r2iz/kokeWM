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
mod mirror_tests;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use super::file::{self, ProfilesError};
use super::{
    HeadMatch, MirrorProblem, MirrorWish, ModeSpec, OutputSettings, Overrides, Profiles,
    left_behind, mirror, mirror_candidates, resolve,
};
use crate::app::corrections::CorrectionFiles;
use crate::app::power::{PowerAsk, PowerHold};
use crate::output::configure::{
    ColorOverrides, DesiredColor, DesiredOutput, DesiredOutputs, Head, HeadId, HeadIdentity, Mode,
    Power, Shows,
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
    /// The heads wanted on that could not be lit: there is nothing on them to mirror.
    unlit: BTreeSet<HeadId>,
    /// A closed lid covers the laptop's panels, which go off if another head shows the
    /// desktop. Never saved.
    covers_panels: bool,
    /// The monitors that show the desktop, as they were all put off at once: nothing is to
    /// show it then, not even a covered panel. Empty otherwise.
    dark: BTreeSet<HeadIdentity>,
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
            unlit: BTreeSet::new(),
            covers_panels: false,
            dark: BTreeSet::new(),
        }
    }

    /// The heads wanted on that could not be lit are `unlit` from now on: what mirrors one
    /// shows what it does without it. Whether they changed.
    pub(crate) fn cannot_light(&mut self, unlit: BTreeSet<HeadId>) -> bool {
        let changed = self.unlit != unlit;
        self.unlit = unlit;
        changed
    }

    /// Whether a closed lid `covers` the laptop's panels from now on. Whether that changed.
    pub(crate) fn cover_panels(&mut self, covers: bool) -> bool {
        let changed = std::mem::replace(&mut self.covers_panels, covers) != covers;
        if changed {
            self.dark.clear();
        }
        changed
    }

    /// These wishes as they are with the lid open.
    pub(crate) fn uncovered(&self) -> Self {
        let mut open = self.clone();
        open.cover_panels(false);
        open
    }

    /// The heads of `heads` that are off only for the closed lid.
    pub(crate) fn covered(&self, heads: &[Head]) -> BTreeSet<HeadId> {
        let covered = self.without_panels(heads, &self.overrides());
        let Some(covered) = covered else {
            return BTreeSet::new();
        };
        let open = resolve(heads, &self.saved, &self.overrides());
        let is_on = |desired: &DesiredOutputs, id| desired.get(id).is_some_and(|o| o.enabled);
        (heads.iter().map(|head| head.id))
            .filter(|&id| is_on(&open, id) && !is_on(&covered, id))
            .collect()
    }

    /// What is wanted of `heads` with the laptop's panels off for its closed lid; `None` with
    /// the lid open, and if no other head would show the desktop then. One the user or a
    /// program put off does not, unless all were put off at once; one that is off for the
    /// idleness or a sleep does, for that ends by itself.
    fn without_panels(&self, heads: &[Head], overrides: &Overrides) -> Option<DesiredOutputs> {
        if !self.covers_panels {
            return None;
        }
        let desired = self.under_the_lid(heads, overrides);
        let desktops = self.desktops(heads, &desired);
        let shows_desktop = desktops
            .iter()
            .any(|monitor| !self.hold(monitor).is_from_outside());
        let dark_as_asked = !desktops.is_empty() && desktops == self.dark;
        (shows_desktop || dark_as_asked).then_some(desired)
    }

    /// Whether one of `heads`, which show `shown`, shows the desktop. One the user or a program
    /// put off does not; one that is off for the idleness or a sleep does, for that ends by
    /// itself.
    pub(crate) fn is_desktop_shown(&self, heads: &[Head], shown: &DesiredOutputs) -> bool {
        heads.iter().any(|head| {
            let output = shown.get(head.id);
            output.is_some_and(DesiredOutput::is_laid_out)
                && !self.hold(&head.identity).is_from_outside()
        })
    }

    /// What is wanted of `heads` but for the panels a closed lid covers, whatever is left then.
    fn under_the_lid(&self, heads: &[Head], overrides: &Overrides) -> DesiredOutputs {
        let panels =
            (heads.iter()).filter(|head| self.covers_panels && head.identity.is_built_in());
        let covered = Overrides {
            covered: panels.map(|head| head.id).collect(),
            ..overrides.clone()
        };
        resolve(heads, &self.saved, &covered)
    }

    /// The monitors of `heads` that show the desktop, `desired` being wanted of them, whether
    /// they are on or not.
    fn desktops(&self, heads: &[Head], desired: &DesiredOutputs) -> BTreeSet<HeadIdentity> {
        let shows_desktop = |head: &&Head| {
            let output = desired.get(head.id);
            output.is_some_and(DesiredOutput::is_laid_out) && !self.unlit.contains(&head.id)
        };
        let desktops = heads.iter().filter(shows_desktop);
        desktops.map(|head| head.identity.clone()).collect()
    }

    /// These wishes, just asked by someone who puts every output there is off at once, or cannot
    /// say that: if they put off all of `heads` that show the desktop, a closed lid lights no
    /// panel for it.
    pub(crate) fn dark_as_asked(&self, heads: &[Head]) -> Self {
        let desktops = self.desktops(heads, &self.under_the_lid(heads, &self.overrides()));
        let mut asked = self.clone();
        asked.dark = desktops;
        let is_off = |monitor| self.hold(monitor).is_from_outside();
        if !asked.dark.iter().all(is_off) {
            asked.dark.clear();
        }
        asked
    }

    /// What the app wants of `heads` ([`resolve`]), those of the monitors a reason holds off
    /// [`Power::Off`]; a head that mirrors another one is powered as that one is, and one that
    /// is black without it is off while every head that shows the desktop is.
    pub(crate) fn desired(&self, heads: &[Head]) -> DesiredOutputs {
        let mut overrides = self.overrides();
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
        let mut desired = self
            .without_panels(heads, &overrides)
            .unwrap_or_else(|| resolve(heads, &self.saved, &overrides));
        for head in heads {
            if let Some(&output) = desired.get(head.id) {
                let power = self.hold(&head.identity).power();
                desired.set(head.id, DesiredOutput { power, ..output });
            }
        }
        let mut desktop = heads
            .iter()
            .filter_map(|head| desired.get(head.id).filter(|output| output.is_laid_out()))
            .peekable();
        let desktop_dark =
            desktop.peek().is_some() && desktop.all(|output| output.power == Power::Off);
        for head in heads {
            let Some(&output) = desired.get(head.id) else {
                continue;
            };
            let power = match output.shows {
                Shows::Desktop => continue,
                Shows::Mirror(source) => desired.get(source).map_or(output.power, |of| of.power),
                Shows::Black if desktop_dark => Power::Off,
                Shows::Black => output.power,
            };
            desired.set(head.id, DesiredOutput { power, ..output });
        }
        desired
    }

    /// Whether `outputs.toml` turns the monitor of `identity` on by name
    /// ([`Profiles::claims`]).
    pub(crate) fn claims(&self, identity: &HeadIdentity) -> bool {
        self.saved.claims(identity)
    }

    /// These wishes with the monitor of `identity` mirroring the one of `source` (one of the
    /// `connected` heads), or none.
    pub(crate) fn mirrored(
        &self,
        identity: &HeadIdentity,
        source: Option<&HeadIdentity>,
        connected: &[Head],
    ) -> Self {
        let wish = source.map_or(MirrorWish::Off, |source| {
            MirrorWish::Of(HeadMatch::alone(source, connected, None))
        });
        let mut mirrored = self.clone();
        mirrored.runtime.set_mirror(identity.clone(), wish);
        mirrored
    }

    /// Why the monitor of `identity` cannot mirror what it is wished to, `heads` being
    /// connected.
    pub(crate) fn mirror_problem(
        &self,
        identity: &HeadIdentity,
        heads: &[Head],
    ) -> Option<MirrorProblem> {
        let head = heads.iter().find(|head| head.identity == *identity)?;
        let overrides = self.overrides();
        mirror::problem(&mirror_candidates(heads, &self.saved, &overrides), head.id)
    }

    /// The runtime changes over the session's.
    fn overrides(&self) -> Overrides {
        let mut overrides = self.runtime.over(&self.session);
        overrides.unlit.clone_from(&self.unlit);
        overrides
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

    /// These wishes after `asks`, each of a monitor, in order ([`Self::powered`]). An on is
    /// asked of the `heads` that mirror its monitor in `shown` too: what held one off before it
    /// mirrored does not hold it once it ends (ADR-041).
    pub(crate) fn powered_many(
        &self,
        asks: &[(HeadIdentity, PowerAsk)],
        heads: &[Head],
        shown: &DesiredOutputs,
    ) -> Self {
        let mut powered = self.clone();
        if asks.iter().any(|(_, ask)| ask.is_from_outside()) {
            powered.dark.clear();
        }
        for (identity, ask) in asks {
            powered = powered.powered(identity, *ask);
            let Some(source) = heads.iter().find(|head| head.identity == *identity) else {
                continue;
            };
            let mirrors = heads.iter().filter(|head| {
                let shows = shown.get(head.id).map(|output| output.shows);
                ask.power() == Power::On && shows == Some(Shows::Mirror(source.id))
            });
            for mirror in mirrors {
                powered = powered.powered(&mirror.identity, *ask);
            }
        }
        powered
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

    /// The monitors the machine's sleep holds off, wherever they are now: on the connector
    /// they were on, on another, or on none.
    pub(crate) fn asleep(&self) -> impl Iterator<Item = &HeadIdentity> {
        self.holds
            .iter()
            .filter(|(_, held)| held.is_for_sleep())
            .map(|(identity, _)| identity)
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

    /// These wishes with the monitor of `identity` lit in `mode` and `color`, which it could be
    /// where what was wanted of it could not. The session's, as a kept color is
    /// ([`Self::kept_color`]): never saved, and only until the mode is asked again.
    pub(crate) fn kept_lit(
        &self,
        identity: &HeadIdentity,
        mode: Mode,
        color: DesiredColor,
    ) -> Self {
        let mut kept = self.kept_color(identity, color);
        let mode = Some(ModeSpec::of(mode));
        let settings = OutputSettings {
            mode,
            hdr_mode: mode,
            ..OutputSettings::default()
        };
        kept.session.change(identity, settings);
        if let Some(mut asked) = kept.runtime.get(identity) {
            asked.mode = None;
            asked.hdr_mode = None;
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
    /// written, and what is wanted stays as it is. Refused without a directory, for a file
    /// that cannot be read, and for a change that the file's other profiles rule out (an
    /// output it mirrors mirrors another one there): the file is left as it is.
    pub(crate) fn save(
        &self,
        identity: &HeadIdentity,
        connected: &[Head],
    ) -> Result<(), ProfilesError> {
        let dir = self.dir.as_deref().ok_or(ProfilesError::NoDirectory)?;
        let mut profiles = file::load(dir)?.unwrap_or_default();
        let settings = self.runtime.get(identity).unwrap_or_default();
        profiles.merge(identity, settings, connected);
        if let Some(wish) = self.runtime.mirror(identity) {
            profiles.merge_mirror(identity, wish);
            profiles.check_mirror_of(identity, connected)?;
        }
        profiles.check_mirrors()?;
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

    /// The files that correct the colors of the monitor of `id`, if its profile names any.
    pub(crate) fn correction(&self, id: &HeadIdentity) -> Option<&CorrectionFiles> {
        self.saved.correction(id)
    }

    /// Whether the monitor of `id` opts in to atomic async page flips (default false).
    pub(crate) fn allows_tearing(&self, id: &HeadIdentity) -> bool {
        [&self.runtime, &self.session]
            .into_iter()
            .find_map(|layer| layer.get(id)?.tearing)
            .or_else(|| self.saved.for_head(id)?.tearing)
            .unwrap_or(false)
    }

    /// Whether the user wants the monitor of `id` in HDR: what turns to it by itself is not.
    pub(crate) fn asks_for_hdr(&self, id: &HeadIdentity) -> bool {
        [&self.runtime, &self.session]
            .iter()
            .find_map(|layer| layer.get(id)?.hdr)
            .or_else(|| self.saved.for_head(id)?.hdr)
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
