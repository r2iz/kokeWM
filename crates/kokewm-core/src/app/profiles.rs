// SPDX-License-Identifier: GPL-3.0-or-later
//! The outputs' profiles (m2-plan 3.23, 4.4): what `outputs.toml` asks of each monitor
//! ([`Profiles`], read, saved and first written by [`file`]), what was changed while running
//! ([`Overrides`]), and [`resolve`], which makes of them and the defaults what the app wants
//! of the heads ([`DesiredOutputs`]); [`OutputWishes`] holds them while kokeWM runs (O2b).
//! Pure but for the file.

pub(crate) mod file;
mod mirror;
#[cfg(test)]
mod tests;
mod wishes;

pub(crate) use mirror::{MirrorFallback, MirrorProblem, MirrorWish, Mirroring};
pub(crate) use wishes::{KeptOff, OutputPacingSettings, OutputWishes, Resort, Sight};

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use koke_color::Nits;
use koke_geom::{
    GlobalLogical, OutputFrame, OutputPlacement, Point, Rect, Scale120, Size, Transform, repack,
};
use koke_timing::FlickerPolicyMode;
use tracing::warn;

use crate::app::corrections::CorrectionFiles;
use crate::output::configure::{
    ColorOverrides, DesiredColor, DesiredOutput, DesiredOutputs, Head, HeadId, HeadIdentity, Mode,
    Power,
};
use crate::output::vrr::VrrMode;

/// Which heads a profile is for: those whose identity has every field it names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HeadMatch {
    pub(crate) make: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) serial: Option<String>,
    pub(crate) connector: Option<String>,
}

impl HeadMatch {
    /// The fields that tell the monitor of `identity` apart: its make, model and serial when
    /// it has a serial (so the profile follows it to another connector), its make, model and
    /// connector when it has none, and only the connector without an EDID.
    pub(crate) fn of(identity: &HeadIdentity) -> Self {
        let field = |value: &str| Some(value.to_owned());
        if identity.make.is_empty() && identity.model.is_empty() {
            return Self {
                connector: field(&identity.connector),
                ..Self::default()
            };
        }
        let has_serial = !identity.serial.is_empty();
        Self {
            make: field(&identity.make),
            model: field(&identity.model),
            serial: has_serial.then(|| identity.serial.clone()),
            connector: (!has_serial).then(|| identity.connector.clone()),
        }
    }

    /// The fields that tell the monitor of `identity` apart from the other monitors of
    /// `connected`, winning over `over` (the profile that applies to it now, if one does):
    /// [`Self::of`]'s, or every field (its connector too) when those match another connected
    /// monitor as well (two identical monitors with the same serial) or do not name more
    /// than `over`.
    fn alone(identity: &HeadIdentity, connected: &[Head], over: Option<&Self>) -> Self {
        let of = Self::of(identity);
        let shared = connected
            .iter()
            .any(|head| head.identity != *identity && of.matches(&head.identity));
        let wins = over.is_none_or(|over| of.specificity() > over.specificity());
        if !shared && wins {
            return of;
        }
        let field = |value: &str| Some(value.to_owned());
        Self {
            make: field(&identity.make),
            model: field(&identity.model),
            serial: field(&identity.serial),
            connector: field(&identity.connector),
        }
    }

    fn matches(&self, identity: &HeadIdentity) -> bool {
        let field =
            |wanted: &Option<String>, actual: &str| wanted.as_deref().is_none_or(|w| w == actual);
        field(&self.make, &identity.make)
            && field(&self.model, &identity.model)
            && field(&self.serial, &identity.serial)
            && field(&self.connector, &identity.connector)
    }

    /// Whether it can match one monitor only: by its serial, or the connector it is on.
    fn names_one(&self) -> bool {
        self.serial.is_some() || self.connector.is_some()
    }

    /// How many fields it names: of two profiles for a head, the one that names more wins.
    fn specificity(&self) -> usize {
        [&self.make, &self.model, &self.serial, &self.connector]
            .into_iter()
            .filter(|field| field.is_some())
            .count()
    }

    /// Whether `other` names every field it names, with the same value: it matches every head
    /// that `other` matches.
    fn is_named_by(&self, other: &Self) -> bool {
        self.pairs(other)
            .all(|(own, others)| own.is_none() || own == others)
    }

    /// Whether some head could match both it and `other`: they name no field differently.
    fn is_compatible(&self, other: &Self) -> bool {
        self.pairs(other)
            .all(|(own, others)| own.is_none() || others.is_none() || own == others)
    }

    fn pairs<'a>(
        &'a self,
        other: &'a Self,
    ) -> impl Iterator<Item = (Option<&'a str>, Option<&'a str>)> {
        [
            (&self.make, &other.make),
            (&self.model, &other.model),
            (&self.serial, &other.serial),
            (&self.connector, &other.connector),
        ]
        .into_iter()
        .map(|(own, others)| (own.as_deref(), others.as_deref()))
    }

    /// Whether it names no field (and so would be for every head).
    fn is_empty(&self) -> bool {
        self.specificity() == 0
    }
}

/// A mode as a profile names it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModeSpec {
    pub(crate) width: i32,
    pub(crate) height: i32,
    /// In millihertz; `None` for the fastest of the size.
    pub(crate) refresh_mhz: Option<u32>,
}

/// How far a mode's refresh may be from the one a profile names: "60" is 59.951 Hz or 60.020.
const REFRESH_TOLERANCE_MHZ: u32 = 500;

impl ModeSpec {
    /// `mode` by its size and refresh.
    pub(crate) fn of(mode: Mode) -> Self {
        Self {
            width: mode.size.w(),
            height: mode.size.h(),
            refresh_mhz: Some(mode.refresh_mhz),
        }
    }

    /// The mode of `modes` it names: of its size, the one with the nearest refresh if that is
    /// within half a hertz, or the fastest if it names no refresh.
    fn pick(&self, modes: &[Mode]) -> Option<Mode> {
        let sized = modes
            .iter()
            .filter(|mode| mode.size.w() == self.width && mode.size.h() == self.height);
        match self.refresh_mhz {
            Some(wanted) => sized
                .min_by_key(|mode| mode.refresh_mhz.abs_diff(wanted))
                .filter(|mode| mode.refresh_mhz.abs_diff(wanted) <= REFRESH_TOLERANCE_MHZ)
                .copied(),
            None => sized.max_by_key(|mode| mode.refresh_mhz).copied(),
        }
    }
}

/// What a profile or a runtime change sets of one output; what it leaves `None` comes from
/// below it (the profile, then the defaults).
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct OutputSettings {
    pub(crate) enabled: Option<bool>,
    /// The mode while the output is SDR (and while HDR, unless `hdr_mode` names one).
    pub(crate) mode: Option<ModeSpec>,
    /// The mode while the output is HDR (m5b-plan H1a); unset, the app picks it from `mode`
    /// under the rules (`output_config::hdr_modes`).
    pub(crate) hdr_mode: Option<ModeSpec>,
    pub(crate) position: Option<Point<i32, GlobalLogical>>,
    pub(crate) scale: Option<Scale120>,
    pub(crate) transform: Option<Transform>,
    pub(crate) hdr: Option<bool>,
    /// Opt-in 10-bit SDR output (ignored while `hdr = true`).
    pub(crate) sdr_10bit: Option<bool>,
    pub(crate) auto_hdr: Option<bool>,
    pub(crate) blue_noise: Option<bool>,
    /// Opt-in permission for atomic async page flips (tearing) on this output.
    pub(crate) tearing: Option<bool>,
    /// SDR white in HDR; kept, and unused, while the output is SDR.
    pub(crate) sdr_white: Option<Nits>,
    /// The display's peak luminance in HDR, over its EDID's; kept, and unused, while the
    /// output is SDR.
    pub(crate) peak: Option<Nits>,
    /// The display's minimum luminance in HDR, over its EDID's; kept as the peak is.
    pub(crate) min: Option<Nits>,
    /// How its VRR runs (m5a-tables 4.1): not part of what the heads are configured as
    /// ([`resolve`] leaves it), read by the VRR policy ([`OutputWishes::vrr_mode`]).
    pub(crate) vrr: Option<VrrMode>,
    /// Opt-in VRR-aware FPS limiter for this output (off by default).
    pub(crate) vrr_limiter: Option<bool>,
    /// Optional explicit FPS cap for the VRR-aware limiter, in millihertz.
    pub(crate) vrr_max_fps_mhz: Option<u32>,
    /// Refresh headroom below effective VRR maximum, in millihertz.
    pub(crate) vrr_headroom_mhz: Option<u32>,
    /// Opt-in low-FPS software LFC compensation with bounded repeats (off by default).
    pub(crate) vrr_lfc_compensation: Option<bool>,
    /// Opt-in VRR flicker-mitigation stability policy (`off`, `clamp`, `hold-fixed`).
    pub(crate) vrr_flicker: Option<FlickerPolicyMode>,
}

impl OutputSettings {
    /// These settings, with `below`'s where these set nothing.
    fn over(self, below: Self) -> Self {
        Self {
            enabled: self.enabled.or(below.enabled),
            mode: self.mode.or(below.mode),
            hdr_mode: self.hdr_mode.or(below.hdr_mode),
            position: self.position.or(below.position),
            scale: self.scale.or(below.scale),
            transform: self.transform.or(below.transform),
            hdr: self.hdr.or(below.hdr),
            sdr_10bit: self.sdr_10bit.or(below.sdr_10bit),
            auto_hdr: self.auto_hdr.or(below.auto_hdr),
            blue_noise: self.blue_noise.or(below.blue_noise),
            tearing: self.tearing.or(below.tearing),
            sdr_white: self.sdr_white.or(below.sdr_white),
            peak: self.peak.or(below.peak),
            min: self.min.or(below.min),
            vrr: self.vrr.or(below.vrr),
            vrr_limiter: self.vrr_limiter.or(below.vrr_limiter),
            vrr_max_fps_mhz: self.vrr_max_fps_mhz.or(below.vrr_max_fps_mhz),
            vrr_headroom_mhz: self.vrr_headroom_mhz.or(below.vrr_headroom_mhz),
            vrr_lfc_compensation: self.vrr_lfc_compensation.or(below.vrr_lfc_compensation),
            vrr_flicker: self.vrr_flicker.or(below.vrr_flicker),
        }
    }
}

/// One `[[output]]` of `outputs.toml`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Profile {
    pub(crate) matcher: HeadMatch,
    pub(crate) settings: OutputSettings,
    pub(crate) correction: CorrectionFiles,
    pub(crate) mirror: Mirroring,
}

/// The profiles of `outputs.toml`, in the file's order.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Profiles {
    pub(crate) outputs: Vec<Profile>,
}

impl Profiles {
    /// Which profile is for the monitor of `identity`, by its index in the file's order: of
    /// the profiles for it, the one that names the most fields, the first of those.
    pub(crate) fn matching(&self, identity: &HeadIdentity) -> Option<usize> {
        self.outputs
            .iter()
            .enumerate()
            .filter(|(_, profile)| profile.matcher.matches(identity))
            .max_by_key(|(index, profile)| (profile.matcher.specificity(), Reverse(*index)))
            .map(|(index, _)| index)
    }

    /// Whether the profile of the monitor of `identity` names the monitor itself (its make,
    /// model or serial, not its connector alone) and turns it on in so many words: what makes
    /// a wired VR headset the desktop's (ADR-044).
    pub(crate) fn claims(&self, identity: &HeadIdentity) -> bool {
        self.matching(identity).is_some_and(|index| {
            let Profile {
                matcher, settings, ..
            } = &self.outputs[index];
            let monitor = [&matcher.make, &matcher.model, &matcher.serial];
            settings.enabled == Some(true) && monitor.iter().any(|field| field.is_some())
        })
    }

    /// Merges `settings` into the profile of the monitor of `identity` ([`Self::matching`]),
    /// over what it sets. A monitor without one, or whose profile applies to another monitor
    /// of `connected` (the connected heads) too, gets a new profile at the end that applies
    /// to it alone and wins over that one (with what that one set under `settings`), so that
    /// saving one monitor never changes another.
    pub(crate) fn merge(
        &mut self,
        identity: &HeadIdentity,
        settings: OutputSettings,
        connected: &[Head],
    ) {
        let matching = self.matching(identity);
        let shared = |index: usize| {
            connected.iter().any(|head| {
                head.identity != *identity && self.outputs[index].matcher.matches(&head.identity)
            })
        };
        match matching {
            Some(index) if !shared(index) => {
                let profile = &mut self.outputs[index].settings;
                *profile = settings.over(*profile);
            }
            _ => {
                let over = matching.map(|index| &self.outputs[index]);
                let profile = Profile {
                    matcher: HeadMatch::alone(identity, connected, over.map(|p| &p.matcher)),
                    settings: over.map_or(settings, |p| settings.over(p.settings)),
                    correction: over
                        .map_or_else(CorrectionFiles::default, |p| p.correction.clone()),
                    mirror: over
                        .map_or_else(Mirroring::default, |p| p.mirror.of_one(identity, connected)),
                };
                self.outputs.push(profile);
            }
        }
    }

    /// Sets what the monitor of `identity` mirrors in its profile, which must be its own
    /// ([`Self::merge`] sees to it).
    fn merge_mirror(&mut self, identity: &HeadIdentity, wish: &MirrorWish) {
        if let Some(index) = self.matching(identity) {
            // Only one profile applies to a monitor: one that mirrors none says nothing.
            self.outputs[index].mirror.wish = (*wish != MirrorWish::Off).then(|| wish.clone());
        }
    }

    /// What the profile of the monitor of `identity` says of mirroring ([`Self::matching`]).
    fn mirror(&self, identity: &HeadIdentity) -> Mirroring {
        self.matching(identity)
            .map(|index| self.outputs[index].mirror.clone())
            .unwrap_or_default()
    }

    /// The files that correct the colors of the monitor of `identity` ([`Self::matching`]), if
    /// it has any.
    fn correction(&self, identity: &HeadIdentity) -> Option<&CorrectionFiles> {
        let files = &self.outputs[self.matching(identity)?].correction;
        (!files.is_empty()).then_some(files)
    }

    /// Whether the profile of the monitor of `identity` ([`Self::matching`]) can be for no other.
    fn is_for_one(&self, identity: &HeadIdentity) -> bool {
        self.matching(identity)
            .is_some_and(|index| self.outputs[index].matcher.names_one())
    }

    /// The settings for the monitor of `identity` ([`Self::matching`]).
    pub(super) fn for_head(&self, identity: &HeadIdentity) -> Option<OutputSettings> {
        self.matching(identity)
            .map(|index| self.outputs[index].settings)
    }
}

/// What was changed while running, by monitor; it wins over the profiles until kokeWM ends.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Overrides {
    by_monitor: BTreeMap<HeadIdentity, OutputSettings>,
    mirrors: BTreeMap<HeadIdentity, MirrorWish>,
    /// The heads that could not be lit, which nothing mirrors.
    unlit: BTreeSet<HeadId>,
    /// The heads under a closed lid, off whatever else is wanted of them.
    covered: BTreeSet<HeadId>,
}

impl Overrides {
    /// Changes the monitor of `identity` to `settings` (replacing an earlier change).
    pub(crate) fn set(&mut self, identity: HeadIdentity, settings: OutputSettings) {
        self.by_monitor.insert(identity, settings);
    }

    /// Changes what `settings` sets of the monitor of `identity`, keeping what an earlier
    /// change set of it otherwise.
    pub(crate) fn change(&mut self, identity: &HeadIdentity, settings: OutputSettings) {
        let earlier = self.get(identity).unwrap_or_default();
        self.set(identity.clone(), settings.over(earlier));
    }

    /// These changes over those of `below`, monitor by monitor and field by field.
    fn over(&self, below: &Self) -> Self {
        let mut layered = below.clone();
        for (identity, &settings) in &self.by_monitor {
            layered.change(identity, settings);
        }
        layered.mirrors.extend(self.mirrors.clone());
        layered
    }

    /// Changes what the monitor of `identity` mirrors.
    fn set_mirror(&mut self, identity: HeadIdentity, wish: MirrorWish) {
        self.mirrors.insert(identity, wish);
    }

    /// What the monitor of `identity` was changed to mirror, if it was.
    fn mirror(&self, identity: &HeadIdentity) -> Option<&MirrorWish> {
        self.mirrors.get(identity)
    }

    pub(super) fn get(&self, identity: &HeadIdentity) -> Option<OutputSettings> {
        self.by_monitor.get(identity).copied()
    }

    /// The monitors changed.
    fn monitors(&self) -> impl Iterator<Item = &HeadIdentity> {
        let mirrors = self.mirrors.keys();
        self.by_monitor
            .keys()
            .chain(mirrors.filter(|identity| !self.by_monitor.contains_key(identity)))
    }

    /// The changes of the monitor known as `from` become those of `to` (the same monitor on
    /// another connector).
    fn moved(&mut self, from: &HeadIdentity, to: HeadIdentity) {
        if let Some(wish) = self.mirrors.remove(from) {
            self.mirrors.insert(to.clone(), wish);
        }
        if let Some(settings) = self.by_monitor.remove(from) {
            self.by_monitor.insert(to, settings);
        }
    }
}

/// Which of `known` the monitor of `identity` (one of the `connected` heads) was known as on
/// a connector it left: the one identity of `known` with its make, model and serial, if
/// `identity` itself is not one of them. `None` for a monitor without a serial (its
/// connector tells it apart), and while another connected head shows a monitor with its
/// make, model and serial (a twin, or its old head still connected: a head powered off
/// holds its disconnect).
fn left_behind<'a>(
    identity: &HeadIdentity,
    connected: &[Head],
    known: impl IntoIterator<Item = &'a HeadIdentity>,
) -> Option<&'a HeadIdentity> {
    let monitor = HeadMatch::of(identity);
    let shown_twice = || {
        connected
            .iter()
            .any(|head| head.identity != *identity && monitor.matches(&head.identity))
    };
    if monitor.serial.is_none() || shown_twice() {
        return None;
    }
    let mut known_as = known.into_iter().filter(|known| monitor.matches(known));
    match (known_as.next(), known_as.next()) {
        (Some(only), None) if only != identity => Some(only),
        _ => None,
    }
}

/// What the app wants of `heads`: for each field, the runtime change if there is one, else
/// the profile's, else the default (enabled, the preferred mode, scale 1, untransformed, SDR,
/// on). A head in HDR is driven in its `hdr_mode` if one is set, else in its `mode` (which
/// the rules may lower: `output_config::hdr_modes`). A head without modes is left out. Outputs without a position go to the right of the
/// others, and the enabled outputs are then packed without gaps or overlaps
/// ([`koke_geom::repack`]; the first head with a position keeps it). A head that mirrors
/// another one has no place among them, and keeps the position asked for it.
pub(crate) fn resolve(heads: &[Head], saved: &Profiles, runtime: &Overrides) -> DesiredOutputs {
    let shows = mirror::shows(&mirror_candidates(heads, saved, runtime));
    let mut chosen = Vec::new();
    for head in heads {
        let Some(&preferred) = head.modes.first() else {
            continue;
        };
        let identity = &head.identity;
        let settings = runtime
            .get(identity)
            .unwrap_or_default()
            .over(saved.for_head(identity).unwrap_or_default());
        let hdr = settings.hdr == Some(true);
        let spec = settings.hdr_mode.filter(|_| hdr).or(settings.mode);
        let mode = spec.map_or(preferred, |spec| {
            spec.pick(&head.modes).unwrap_or_else(|| {
                warn!(
                    connector = %identity.connector,
                    "the head has no mode {}x{} at the refresh asked for; driving its \
                     preferred mode",
                    spec.width,
                    spec.height
                );
                preferred
            })
        });
        let color = if hdr {
            DesiredColor::Hdr(ColorOverrides {
                reference_white: settings.sdr_white,
                peak: settings.peak,
                min: settings.min,
            })
        } else if settings.sdr_10bit == Some(true) {
            DesiredColor::Sdr10
        } else {
            DesiredColor::Sdr
        };
        let output = DesiredOutput {
            enabled: settings.enabled.unwrap_or(true) && !runtime.covered.contains(&head.id),
            mode,
            position: settings.position.unwrap_or(Point::new(0, 0)),
            scale: settings.scale.unwrap_or(Scale120::ONE),
            transform: settings.transform.unwrap_or(Transform::Normal),
            color,
            power: Power::On,
            shows: shows.get(&head.id).copied().unwrap_or_default(),
        };
        chosen.push((head.id, output, settings.position.is_some()));
    }

    let mut slots: Vec<Slot> = chosen
        .iter()
        .filter(|(_, output, _)| output.is_laid_out())
        .map(|(head, output, positioned)| Slot {
            head: *head,
            position: positioned.then_some(output.position),
            size: logical_size(output),
        })
        .collect();
    // The positioned ones first: the first of them keeps its position.
    slots.sort_by_key(|slot| slot.position.is_none());
    let origins = lay_out(&slots);

    let mut desired = DesiredOutputs::default();
    for (head, mut output, _) in chosen {
        if let Some(&origin) = origins.get(&head) {
            output.position = origin;
        }
        desired.set(head, output);
    }
    desired
}

/// The heads of `heads` that can be driven, with whether each is wanted on and what it
/// mirrors.
fn mirror_candidates<'a>(
    heads: &'a [Head],
    saved: &Profiles,
    runtime: &Overrides,
) -> Vec<mirror::Candidate<'a>> {
    heads
        .iter()
        .filter(|head| !head.modes.is_empty())
        .map(|head| {
            let identity = &head.identity;
            let settings = runtime
                .get(identity)
                .unwrap_or_default()
                .over(saved.for_head(identity).unwrap_or_default());
            let profile = saved.mirror(identity);
            mirror::Candidate {
                head: head.id,
                identity,
                enabled: settings.enabled.unwrap_or(true)
                    && !runtime.unlit.contains(&head.id)
                    && !runtime.covered.contains(&head.id),
                mirror: runtime.mirror(identity).cloned().or(profile.wish),
                alone: runtime.mirror(identity).is_some() || saved.is_for_one(identity),
                fallback: profile.fallback.unwrap_or_default(),
            }
        })
        .collect()
}

/// The output's size in the layout.
fn logical_size(output: &DesiredOutput) -> Size<i32, GlobalLogical> {
    OutputFrame::new(
        Point::new(0, 0),
        output.mode.size,
        output.scale,
        output.transform,
    )
    .expect("a mode of at most 65535 pixels a side (KMS) makes an output frame at any scale")
    .logical_rect()
    .size()
}

/// An enabled output to lay out.
struct Slot {
    head: HeadId,
    /// Where the output was asked to be, if anywhere.
    position: Option<Point<i32, GlobalLogical>>,
    size: Size<i32, GlobalLogical>,
}

/// Where each of `slots` goes: those without a position in a row to the right of the
/// rightmost before them, then all packed.
fn lay_out(slots: &[Slot]) -> BTreeMap<HeadId, Point<i32, GlobalLogical>> {
    let mut placements: Vec<OutputPlacement> = Vec::new();
    for slot in slots {
        let origin = slot.position.unwrap_or_else(|| {
            placements
                .iter()
                .map(|placement| placement.before)
                .max_by_key(Rect::right)
                .map_or(Point::new(0, 0), |rightmost| {
                    Point::new(rightmost.right(), rightmost.top())
                })
        });
        let before = Rect::new(origin, slot.size).unwrap_or_else(|_| Rect::from_size(slot.size));
        placements.push(OutputPlacement {
            before,
            size: slot.size,
        });
    }
    let rects = repack(&placements).unwrap_or_else(|error| {
        warn!(%error, "the outputs cannot be packed; leaving them where they were asked to be");
        placements
            .iter()
            .map(|placement| placement.before)
            .collect()
    });
    slots
        .iter()
        .zip(rects)
        .map(|(slot, rect)| (slot.head, rect.origin()))
        .collect()
}
