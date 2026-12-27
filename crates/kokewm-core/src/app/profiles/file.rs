// SPDX-License-Identifier: GPL-3.0-or-later
//! `outputs.toml` (m2-plan 3.23, appendix B): one `[[output]]` per monitor, read into
//! [`Profiles`] with every key and value checked; the first file, written from what runs
//! when there is none; and the profiles saved over it whole (m2-plan O2b, `--save`). Both
//! writes put a whole file in place: the first beside its place, then linked there (never
//! over anything); a save beside the file, or the target of its symlinks, then renamed over
//! it.

#[cfg(test)]
mod tests;

use std::fs::{self, File};
use std::io::{self, Write};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use garde::Validate;
use koke_color::Nits;
use koke_geom::{GlobalLogical, Point, Scale120, ScaleError, Transform};
use koke_timing::FlickerPolicyMode;
use serde::Deserialize;

use super::{
    HeadMatch, MirrorFallback, MirrorProblem, MirrorWish, Mirroring, ModeSpec, OutputSettings,
    Overrides, Profile, Profiles, mirror, mirror_candidates,
};
use crate::app::corrections::CorrectionFiles;
use crate::app::tty::color::{MIN_RANGE, PEAK_RANGE, REFERENCE_WHITE_RANGE};
use crate::output::configure::{ColorOverrides, DesiredColor, DesiredOutputs, Head, HeadIdentity};
use crate::output::vrr::VrrMode;

/// The file's name in the configuration directory.
pub(crate) const FILE_NAME: &str = "outputs.toml";

/// How many symlinks a chain to the file may have (Linux's `MAXSYMLINKS`).
const LINK_LIMIT: usize = 40;

/// How far from the origin a position may be, in logical pixels.
const POSITION_LIMIT: i32 = 1_000_000;

const FPS_RANGE: RangeInclusive<f64> = 1.0..=1000.0;
const HEADROOM_RANGE: RangeInclusive<f64> = 0.0..=60.0;

/// The editor checks the shape of a mode. Only `mode` checks the numeric limits.
#[cfg(test)]
const MODE_PATTERN: &str =
    r"^\+?0*[1-9][0-9]*x\+?0*[1-9][0-9]*(@\+?([0-9]+(\.[0-9]*)?|\.[0-9]+)([eE][+-]?[0-9]+)?)?$";

/// The names of the transforms, as sway and kanshi spell them.
const TRANSFORMS: [(&str, Transform); 8] = [
    ("normal", Transform::Normal),
    ("90", Transform::_90),
    ("180", Transform::_180),
    ("270", Transform::_270),
    ("flipped", Transform::Flipped),
    ("flipped-90", Transform::Flipped90),
    ("flipped-180", Transform::Flipped180),
    ("flipped-270", Transform::Flipped270),
];

/// Why `outputs.toml` could not be read or written.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ProfilesError {
    #[error("{}: {source}", .path.display())]
    Io { path: PathBuf, source: io::Error },
    /// Not TOML, an unknown key, a value of the wrong type or a missing `match`.
    #[error("outputs.toml: {0}")]
    Syntax(#[from] toml::de::Error),
    /// The original TOML error followed by all affected paths in the schema.
    #[error("outputs.toml: {source}\n{details}")]
    SyntaxWithDetails {
        source: toml::de::Error,
        details: String,
    },
    /// Invalid settings in file order, each with its one-based output number.
    #[error("{}", .0.join("\n"))]
    Validation(Vec<String>),
    /// The `[[output]]` at `index` (from 0) has a value out of its range.
    #[error("outputs.toml, [[output]] {}: {problem}", .index + 1)]
    Entry { index: usize, problem: EntryProblem },
    /// There is no configuration directory to write `outputs.toml` to.
    #[error("kokeWM runs without a configuration directory")]
    NoDirectory,
}

/// What is wrong with one `[[output]]`.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub(crate) enum EntryProblem {
    #[error("`match` names no field, so it would match every monitor")]
    EmptyMatch,
    #[error("mode {0:?} is not WIDTHxHEIGHT or WIDTHxHEIGHT@HZ")]
    Mode(String),
    #[error("hdr_mode {0:?} is not WIDTHxHEIGHT or WIDTHxHEIGHT@HZ")]
    HdrMode(String),
    #[error(transparent)]
    Scale(ScaleError),
    #[error("position {0:?} is more than {POSITION_LIMIT} pixels from the origin")]
    Position([i32; 2]),
    #[error(
        "transform {0:?} is not normal, 90, 180, 270, flipped, flipped-90, flipped-180 or \
         flipped-270"
    )]
    Transform(String),
    #[error("vrr {0:?} is not off, on-demand or always")]
    Vrr(String),
    #[error("vrr_max_fps {0} is outside 1..=1000 Hz")]
    VrrMaxFps(f64),
    #[error("vrr_headroom_hz {0} is outside 0..=60 Hz")]
    VrrHeadroom(f64),
    #[error("vrr_flicker {0:?} is not off, clamp or hold-fixed")]
    VrrFlicker(String),
    #[error("mirror is empty: name an output, or \"off\"")]
    MirrorEmpty,
    #[error("mirror: {0}")]
    Mirror(MirrorProblem),
    #[error("mirror_fallback {0:?} is not normal or black")]
    MirrorFallback(String),
    #[error(
        "sdr_white {value} is outside {min}..={max} cd/m²",
        value = .0,
        min = REFERENCE_WHITE_RANGE.start(),
        max = REFERENCE_WHITE_RANGE.end()
    )]
    SdrWhite(f64),
    #[error(
        "peak {value} is outside {min}..={max} cd/m²",
        value = .0,
        min = PEAK_RANGE.start(),
        max = PEAK_RANGE.end()
    )]
    Peak(f64),
    #[error(
        "min {value} is outside {min}..={max} cd/m²",
        value = .0,
        min = MIN_RANGE.start(),
        max = MIN_RANGE.end()
    )]
    Min(f64),
}

/// Monitor profiles for kokeWM.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub(crate) struct Document {
    /// One profile per monitor.
    #[serde(default)]
    output: Vec<Entry>,
}

/// Settings for outputs matching the given monitor identity.
#[derive(Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
#[garde(allow_unvalidated)]
struct Entry {
    /// Match every specified field. At least one field is required.
    #[serde(rename = "match", with = "Match")]
    #[garde(rename("match"), custom(nonempty_match))]
    matcher: HeadMatch,
    /// Set to false to turn the output off.
    enabled: Option<bool>,
    /// WIDTHxHEIGHT or WIDTHxHEIGHT@HZ. Each side is 1–65535 pixels.
    /// Omit the refresh rate to use the fastest available, or specify up to 1000 Hz.
    #[garde(inner(custom(valid_mode)))]
    #[cfg_attr(test, schemars(pattern(MODE_PATTERN)))]
    mode: Option<String>,
    /// Override the mode while HDR is active, using WIDTHxHEIGHT or WIDTHxHEIGHT@HZ.
    #[garde(inner(custom(valid_mode)))]
    #[cfg_attr(test, schemars(pattern(MODE_PATTERN)))]
    hdr_mode: Option<String>,
    /// Output scale, rounded to the nearest 1/120 step from 1/120 through 16.
    #[garde(inner(custom(valid_scale)))]
    #[cfg_attr(test, schemars(extend(
        "minimum" = 0.5 / 120.0,
        "exclusiveMaximum" = (f64::from(Scale120::MAX_WIRE) + 0.5) / 120.0
    )))]
    scale: Option<f64>,
    /// Top-left corner [x, y] in logical pixels.
    #[garde(custom(valid_position))]
    #[cfg_attr(test, schemars(inner(range(min = -POSITION_LIMIT, max = POSITION_LIMIT))))]
    position: Option<[i32; 2]>,
    /// Rotate or mirror the image.
    #[garde(inner(custom(known_name(TRANSFORMS, EntryProblem::Transform))))]
    #[cfg_attr(test, schemars(extend("enum" = TRANSFORMS.map(|(name, _)| name))))]
    transform: Option<String>,
    /// Enable HDR10 output.
    hdr: Option<bool>,
    /// Use 10-bit buffers in SDR mode.
    sdr_10bit: Option<bool>,
    /// Allow automatic switching to HDR when content requests it.
    auto_hdr: Option<bool>,
    /// Enable blue-noise dithering.
    blue_noise: Option<bool>,
    /// ICC profile of the monitor, applied while the output is SDR. A relative path starts
    /// from the configuration directory.
    icc_profile: Option<String>,
    /// 3D LUT (.cube) of the look you want, applied before the ICC profile and also only in
    /// SDR. A relative path starts from the configuration directory.
    lut: Option<String>,
    /// Allow tearing for eligible fullscreen surfaces.
    tearing: Option<bool>,
    /// SDR white level in HDR, in cd/m².
    #[garde(range(min = *REFERENCE_WHITE_RANGE.start(), max = *REFERENCE_WHITE_RANGE.end()), custom(check_nan))]
    sdr_white: Option<f64>,
    /// Override the display's peak HDR luminance in cd/m².
    #[garde(range(min = *PEAK_RANGE.start(), max = *PEAK_RANGE.end()), custom(check_nan))]
    peak: Option<f64>,
    /// Override the display's minimum HDR luminance in cd/m².
    #[garde(range(min = *MIN_RANGE.start(), max = *MIN_RANGE.end()), custom(check_nan))]
    min: Option<f64>,
    /// Variable refresh rate policy. The default is on-demand.
    #[garde(inner(custom(known_name(VrrMode::NAMED, EntryProblem::Vrr))))]
    #[cfg_attr(test, schemars(extend("enum" = VrrMode::NAMED.map(|(name, _)| name))))]
    vrr: Option<String>,
    /// Enable the VRR-aware frame rate limiter.
    vrr_limiter: Option<bool>,
    /// Maximum frame rate for the VRR limiter, in frames per second.
    #[garde(range(min = *FPS_RANGE.start(), max = *FPS_RANGE.end()), custom(check_nan))]
    vrr_max_fps: Option<f64>,
    /// Margin below the maximum refresh rate, in Hz.
    #[garde(range(min = *HEADROOM_RANGE.start(), max = *HEADROOM_RANGE.end()), custom(check_nan))]
    vrr_headroom_hz: Option<f64>,
    /// Enable low frame rate compensation.
    vrr_lfc_compensation: Option<bool>,
    /// Mitigate VRR flicker by clamping changes or temporarily holding a fixed refresh.
    #[garde(inner(custom(known_name(FlickerPolicyMode::NAMED, EntryProblem::VrrFlicker))))]
    #[cfg_attr(test, schemars(extend("enum" = FlickerPolicyMode::NAMED.map(|(name, _)| name))))]
    vrr_flicker: Option<String>,
    /// Show the image of another output: its connector name, or a table as in match.
    /// "off" shows the desktop, which is the default.
    #[garde(inner(custom(named_mirror)))]
    mirror: Option<MirrorEntry>,
    /// What to show while the mirrored output is unplugged or turned off: the desktop
    /// (normal, the default) or black.
    #[garde(inner(custom(known_name(MirrorFallback::NAMED, EntryProblem::MirrorFallback))))]
    #[cfg_attr(test, schemars(extend("enum" = MirrorFallback::NAMED.map(|(name, _)| name))))]
    mirror_fallback: Option<String>,
}

/// The value of `mirror` that mirrors none.
const MIRROR_OFF: &str = "off";

/// The output to mirror.
#[derive(Clone, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(
    untagged,
    expecting = "expected a connector name, \"off\", or a table of make, model, serial and connector"
)]
enum MirrorEntry {
    /// Its connector name, such as DP-1, or off.
    Named(#[cfg_attr(test, schemars(length(min = 1)))] String),
    /// Every specified field must match. At least one field is required.
    Matched(#[serde(with = "Match")] HeadMatch),
}

impl MirrorEntry {
    fn wish(self) -> Result<MirrorWish, EntryProblem> {
        let source = match self {
            Self::Named(name) if name == MIRROR_OFF => return Ok(MirrorWish::Off),
            Self::Named(name) => HeadMatch {
                connector: (!name.is_empty()).then_some(name),
                ..HeadMatch::default()
            },
            Self::Matched(source) => source,
        };
        if source.is_empty() {
            return Err(EntryProblem::MirrorEmpty);
        }
        Ok(MirrorWish::Of(source))
    }
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(extend("minProperties" = 1)))]
#[serde(remote = "HeadMatch", deny_unknown_fields)]
struct Match {
    /// Manufacturer reported by the display's EDID.
    make: Option<String>,
    /// Model reported by the display's EDID.
    model: Option<String>,
    /// Serial number reported by the display's EDID.
    serial: Option<String>,
    /// Connector name, such as DP-1 or HDMI-A-2.
    connector: Option<String>,
}

fn nonempty_match(matcher: &HeadMatch, _: &()) -> garde::Result {
    if matcher.is_empty() {
        return Err(garde::Error::new(EntryProblem::EmptyMatch));
    }
    Ok(())
}

fn named_mirror(value: &MirrorEntry, _: &()) -> garde::Result {
    value.clone().wish().map(|_| ()).map_err(garde::Error::new)
}

fn valid_mode(value: &str, _: &()) -> garde::Result {
    mode(value).map(|_| ()).map_err(garde::Error::new)
}

fn valid_scale(value: &f64, _: &()) -> garde::Result {
    Scale120::from_f64_rounded(*value)
        .map(|_| ())
        .map_err(garde::Error::new)
}

fn valid_position(value: &Option<[i32; 2]>, _: &()) -> garde::Result {
    value
        .map(position)
        .transpose()
        .map(|_| ())
        .map_err(garde::Error::new)
}

fn known_name<T, const N: usize>(
    names: [(&'static str, T); N],
    problem: fn(String) -> EntryProblem,
) -> impl FnOnce(&str, &()) -> garde::Result {
    move |value, _| {
        if names.iter().any(|(name, _)| *name == value) {
            return Ok(());
        }
        Err(garde::Error::new(problem(value.to_owned())))
    }
}

// Garde's range rule compares with < and >, both false for NaN.
fn check_nan(value: &Option<f64>, _: &()) -> garde::Result {
    if value.is_some_and(f64::is_nan) {
        return Err(garde::Error::new("expected a finite number"));
    }
    Ok(())
}

impl Profiles {
    /// Reads the text of an `outputs.toml`, refusing unknown keys and values out of range.
    pub(crate) fn parse(text: &str) -> Result<Self, ProfilesError> {
        let document: Document = toml::from_str(text).map_err(|source| {
            let diagnostics = crate::config::diagnose_outputs(text);
            if diagnostics.len() > 1 {
                ProfilesError::SyntaxWithDetails {
                    source,
                    details: diagnostics.join("\n"),
                }
            } else {
                ProfilesError::Syntax(source)
            }
        })?;
        let mut problems = Vec::new();
        for (index, entry) in document.output.iter().enumerate() {
            entry.diagnose(index, &mut problems);
        }
        let outputs = document
            .output
            .into_iter()
            .enumerate()
            .map(|(index, entry)| {
                entry
                    .profile()
                    .map_err(|problem| ProfilesError::Entry { index, problem })
            })
            .collect::<Result<_, _>>();
        match (outputs, problems.len()) {
            (Ok(outputs), 0) => {
                let profiles = Self { outputs };
                profiles.check_mirrors()?;
                Ok(profiles)
            }
            // A single conversion error carries the original typed problem.
            (Err(error), 0 | 1) => Err(error),
            _ => Err(ProfilesError::Validation(problems)),
        }
    }

    /// Refuses what the monitor of `identity` mirrors if these profiles alone rule it out
    /// with the `connected` heads. A head they turn off, the source or the monitor itself, does
    /// not: it mirrors, or is mirrored, once on.
    pub(super) fn check_mirror_of(
        &self,
        identity: &HeadIdentity,
        connected: &[Head],
    ) -> Result<(), ProfilesError> {
        let heads = mirror_candidates(connected, self, &Overrides::default());
        let head = connected.iter().find(|head| head.identity == *identity);
        match head.and_then(|head| mirror::problem(&heads, head.id)) {
            None | Some(MirrorProblem::Off(_) | MirrorProblem::Disabled) => Ok(()),
            Some(problem) => Err(ProfilesError::Entry {
                index: self.matching(identity).unwrap_or_default(),
                problem: EntryProblem::Mirror(problem),
            }),
        }
    }

    /// Refuses the outputs that mirror themselves, or an output that mirrors another one.
    pub(super) fn check_mirrors(&self) -> Result<(), ProfilesError> {
        let mut refused: Vec<ProfilesError> = mirror::check(&self.outputs)
            .into_iter()
            .map(|(index, problem)| ProfilesError::Entry {
                index,
                problem: EntryProblem::Mirror(problem),
            })
            .collect();
        match refused.len() {
            0 => Ok(()),
            1 => Err(refused.remove(0)),
            _ => Err(ProfilesError::Validation(
                refused.iter().map(ToString::to_string).collect(),
            )),
        }
    }
}

impl Entry {
    /// Use the same units, limits and rejected values as a single entry error.
    fn diagnose(&self, index: usize, problems: &mut Vec<String>) {
        let Err(report) = self.validate() else {
            return;
        };
        for (path, error) in report.into_inner() {
            let problem = match path.to_string().as_str() {
                "hdr_mode" => self.hdr_mode.clone().map(EntryProblem::HdrMode),
                "sdr_white" => self.sdr_white.map(EntryProblem::SdrWhite),
                "peak" => self.peak.map(EntryProblem::Peak),
                "min" => self.min.map(EntryProblem::Min),
                "vrr_max_fps" => self.vrr_max_fps.map(EntryProblem::VrrMaxFps),
                "vrr_headroom_hz" => self.vrr_headroom_hz.map(EntryProblem::VrrHeadroom),
                _ => None,
            };
            let message = problem.map_or_else(|| error.to_string(), |problem| problem.to_string());
            problems.push(format!("outputs.toml, [[output]] {}: {message}", index + 1));
        }
    }

    fn profile(self) -> Result<Profile, EntryProblem> {
        let matcher = self.matcher;
        if matcher.is_empty() {
            return Err(EntryProblem::EmptyMatch);
        }
        let settings = OutputSettings {
            enabled: self.enabled,
            mode: self.mode.as_deref().map(mode).transpose()?,
            hdr_mode: self.hdr_mode.as_deref().map(mode).transpose()?,
            position: self.position.map(position).transpose()?,
            scale: self
                .scale
                .map(Scale120::from_f64_rounded)
                .transpose()
                .map_err(EntryProblem::Scale)?,
            transform: self.transform.map(transform).transpose()?,
            hdr: self.hdr,
            sdr_10bit: self.sdr_10bit,
            auto_hdr: self.auto_hdr,
            blue_noise: self.blue_noise,
            tearing: self.tearing,
            sdr_white: self.sdr_white.map(sdr_white).transpose()?,
            peak: self
                .peak
                .map(|cd| luminance(cd, &PEAK_RANGE).ok_or(EntryProblem::Peak(cd)))
                .transpose()?,
            min: self
                .min
                .map(|cd| luminance(cd, &MIN_RANGE).ok_or(EntryProblem::Min(cd)))
                .transpose()?,
            vrr: self
                .vrr
                .map(|name| VrrMode::from_name(&name).ok_or(EntryProblem::Vrr(name)))
                .transpose()?,
            vrr_limiter: self.vrr_limiter,
            vrr_max_fps_mhz: self
                .vrr_max_fps
                .map(|hz| hz_to_mhz(hz, FPS_RANGE).ok_or(EntryProblem::VrrMaxFps(hz)))
                .transpose()?,
            vrr_headroom_mhz: self
                .vrr_headroom_hz
                .map(|hz| hz_to_mhz(hz, HEADROOM_RANGE).ok_or(EntryProblem::VrrHeadroom(hz)))
                .transpose()?,
            vrr_lfc_compensation: self.vrr_lfc_compensation,
            vrr_flicker: self
                .vrr_flicker
                .map(|name| {
                    FlickerPolicyMode::from_name(&name).ok_or(EntryProblem::VrrFlicker(name))
                })
                .transpose()?,
        };
        let mirror = Mirroring {
            wish: self.mirror.map(MirrorEntry::wish).transpose()?,
            fallback: self
                .mirror_fallback
                .map(|name| {
                    (MirrorFallback::NAMED.iter())
                        .find(|(known, _)| *known == name)
                        .map(|&(_, fallback)| fallback)
                        .ok_or(EntryProblem::MirrorFallback(name))
                })
                .transpose()?,
        };
        Ok(Profile {
            matcher,
            settings,
            correction: CorrectionFiles {
                lut: self.lut,
                icc_profile: self.icc_profile,
            },
            mirror,
        })
    }
}

/// `WIDTHxHEIGHT` or `WIDTHxHEIGHT@HZ`: sides of 1 to 65535 pixels, a refresh above 0 and up to
/// 1000 Hz.
fn mode(text: &str) -> Result<ModeSpec, EntryProblem> {
    let refused = || EntryProblem::Mode(text.to_owned());
    let (size, refresh) = match text.split_once('@') {
        Some((size, refresh)) => (size, Some(refresh)),
        None => (text, None),
    };
    let (width, height) = size.split_once('x').ok_or_else(refused)?;
    let side = |side: &str| {
        side.parse::<u16>()
            .ok()
            .filter(|&side| side > 0)
            .map(i32::from)
            .ok_or_else(refused)
    };
    let refresh_mhz = refresh
        .map(|hz| {
            hz.parse::<f64>()
                .ok()
                .filter(|hz| *hz > 0.0 && *hz <= 1000.0)
                .map(|hz| (hz * 1000.0).round() as u32)
                .ok_or_else(refused)
        })
        .transpose()?;
    Ok(ModeSpec {
        width: side(width)?,
        height: side(height)?,
        refresh_mhz,
    })
}

fn position([x, y]: [i32; 2]) -> Result<Point<i32, GlobalLogical>, EntryProblem> {
    let near = |v: i32| v.unsigned_abs() <= POSITION_LIMIT.unsigned_abs();
    if near(x) && near(y) {
        Ok(Point::new(x, y))
    } else {
        Err(EntryProblem::Position([x, y]))
    }
}

fn transform(name: String) -> Result<Transform, EntryProblem> {
    TRANSFORMS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|&(_, transform)| transform)
        .ok_or(EntryProblem::Transform(name))
}

fn sdr_white(cd_per_m2: f64) -> Result<Nits, EntryProblem> {
    luminance(cd_per_m2, &REFERENCE_WHITE_RANGE).ok_or(EntryProblem::SdrWhite(cd_per_m2))
}

/// `cd_per_m2` if it is within `range`.
fn luminance(cd_per_m2: f64, range: &RangeInclusive<f64>) -> Option<Nits> {
    range
        .contains(&cd_per_m2)
        .then(|| Nits::new(cd_per_m2).ok())
        .flatten()
}

/// Finite frequency in `range` converted to millihertz.
fn hz_to_mhz(hz: f64, range: RangeInclusive<f64>) -> Option<u32> {
    if !hz.is_finite() || !range.contains(&hz) {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "validated finite non-negative Hz within range"
    )]
    let mhz = (hz * 1000.0).round() as u32;
    Some(mhz)
}

/// The profiles of `dir`'s `outputs.toml` (following a symlink), or `None` if there is no
/// such file.
pub(crate) fn load(dir: &Path) -> Result<Option<Profiles>, ProfilesError> {
    let path = dir.join(FILE_NAME);
    match fs::read_to_string(&path) {
        Ok(text) => Profiles::parse(&text).map(Some),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(ProfilesError::Io { path, source }),
    }
}

/// Writes `dir`'s first `outputs.toml`, asking for what `desired` wants of `heads`, making
/// `dir` if need be. Returns whether it wrote it: a file (or anything else, a symlink that
/// names nothing yet too) already in its place is left as it is. The file is written whole
/// beside its place and synced before it is linked there, so that a write that fails leaves
/// nothing in its place.
pub(crate) fn write_first(
    dir: &Path,
    heads: &[Head],
    desired: &DesiredOutputs,
) -> Result<bool, ProfilesError> {
    make_dir(dir)?;
    let path = dir.join(FILE_NAME);
    let beside = beside(&path, ".kokewm-first");
    let text = render(&running(heads, desired));
    let written = File::create(&beside).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()
    });
    let placed = match written {
        Err(source) => Err(ProfilesError::Io {
            path: beside.clone(),
            source,
        }),
        Ok(()) => match fs::hard_link(&beside, &path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(source) => Err(ProfilesError::Io { path, source }),
        },
    };
    let _ = fs::remove_file(&beside);
    placed
}

/// Writes `profiles` as `dir`'s `outputs.toml` (through a chain of symlinks, to the name at
/// its end, also when that names nothing yet), making `dir` if need be: the whole file at
/// once, written beside it and renamed over it. A symlink into a directory that is not
/// there is refused (that directory is not made), and so is a loop of symlinks.
pub(crate) fn save(dir: &Path, profiles: &Profiles) -> Result<(), ProfilesError> {
    make_dir(dir)?;
    let link = dir.join(FILE_NAME);
    let path = destination(&link).map_err(|source| ProfilesError::Io { path: link, source })?;
    let io_error = |path: &Path| {
        let path = path.to_owned();
        move |source| ProfilesError::Io { path, source }
    };
    let beside = beside(&path, ".kokewm-save");
    let written = fs::write(&beside, render(profiles))
        .map_err(io_error(&beside))
        .and_then(|()| fs::rename(&beside, &path).map_err(io_error(&path)));
    if written.is_err() {
        let _ = fs::remove_file(&beside);
    }
    written
}

/// Where writing `link` puts the file: the name at the end of its chain of symlinks (each
/// relative target from the directory of the link that names it), also when the last names
/// nothing yet; `link` itself when it is no symlink. A chain of more than [`LINK_LIMIT`]
/// is taken for a loop (`ELOOP`), as the kernel takes it.
fn destination(link: &Path) -> io::Result<PathBuf> {
    let mut path = link.to_owned();
    for _ in 0..=LINK_LIMIT {
        match fs::read_link(&path) {
            Ok(target) => {
                path = match path.parent() {
                    Some(dir) => dir.join(target),
                    None => target,
                };
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::InvalidInput | io::ErrorKind::NotFound
                ) =>
            {
                return Ok(path);
            }
            Err(error) => return Err(error),
        }
    }
    Err(rustix::io::Errno::LOOP.into())
}

/// `path` with `suffix` added to its name: a file written there, in the same directory, is
/// then renamed or linked over `path`.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut beside = path.as_os_str().to_owned();
    beside.push(suffix);
    PathBuf::from(beside)
}

/// Makes `dir` and its parents, if need be.
fn make_dir(dir: &Path) -> Result<(), ProfilesError> {
    fs::create_dir_all(dir).map_err(|source| ProfilesError::Io {
        path: dir.to_owned(),
        source,
    })
}

const HEADER: &str = "\
#:schema ./schemas/outputs.schema.json

# kokeWM's outputs: one [[output]] per monitor. kokeWM wrote this file for the monitors it
# found when it started without one, and writes a monitor's settings into it when asked to
# save them (kokectl output ... --save); edit it freely (a save keeps the settings, not the
# comments).
#   match      the monitor: make, model and serial from its EDID (a monitor without a
#              serial also by its connector, one without an EDID only by it)
#   enabled    false turns the output off
#   mode       \"WIDTHxHEIGHT\" (the fastest refresh) or \"WIDTHxHEIGHT@HZ\"
#   hdr_mode   the mode while hdr is true, as mode is named; without it, mode, or the
#              fastest refresh of its size that config.toml's hdr_max_refresh_hz allows
#   scale      a multiple of 1/120 (1.5 is 180/120)
#   position   [x, y] of the top-left corner, in logical pixels
#   transform  normal, 90, 180, 270, flipped, flipped-90, flipped-180 or flipped-270
#   sdr_10bit  true for 10-bit buffers in SDR mode (default false).
#   hdr        true for HDR10; sdr_white is SDR white in it, 80 to 480 cd/m²; peak and
#              min are the display's luminance in it over its EDID's, 80 to 10000 and 0
#              to 5 cd/m²
#   icc_profile  the monitor's ICC profile, for its colors while it is SDR; a relative path
#              starts from this file's directory
#   lut        a 3D LUT (.cube) of the look you want, applied before icc_profile and named
#              as it is
#   vrr        off, on-demand (VRR while a fullscreen window, a game or a [[vrr.rule]] of
#              config.toml asks for it; the default) or always
#   tearing    true to opt in to atomic async page flips for eligible fullscreen surfaces
#   mirror     another output whose image this one shows: its connector (\"DP-2\") or a table
#              as in match; the output then has no place of its own on the desktop
#   mirror_fallback  what it shows while that output is not there: normal (the desktop; the
#              default) or black
";

/// The profiles of the first `outputs.toml`: what `desired` wants of each head of `heads`
/// it lists, matched as [`HeadMatch::of`] tells its monitor apart.
fn running(heads: &[Head], desired: &DesiredOutputs) -> Profiles {
    let outputs = heads
        .iter()
        .filter_map(|head| {
            let output = desired.get(head.id)?;
            let size = output.mode.size;
            let (hdr, sdr_10bit, overrides) = match output.color {
                DesiredColor::Sdr => (false, None, ColorOverrides::default()),
                DesiredColor::Sdr10 => (false, Some(true), ColorOverrides::default()),
                DesiredColor::Hdr(overrides) => (true, None, overrides),
            };
            let settings = OutputSettings {
                enabled: (!output.enabled).then_some(false),
                mode: Some(ModeSpec {
                    width: size.w(),
                    height: size.h(),
                    refresh_mhz: Some(output.mode.refresh_mhz),
                }),
                hdr_mode: None,
                position: Some(output.position),
                scale: Some(output.scale),
                transform: (output.transform != Transform::Normal).then_some(output.transform),
                hdr: Some(hdr),
                sdr_10bit,
                auto_hdr: None,
                blue_noise: None,
                tearing: None,
                sdr_white: overrides.reference_white,
                peak: overrides.peak,
                min: overrides.min,
                vrr: None,
                vrr_limiter: None,
                vrr_max_fps_mhz: None,
                vrr_headroom_mhz: None,
                vrr_lfc_compensation: None,
                vrr_flicker: None,
            };
            Some(Profile {
                matcher: HeadMatch::of(&head.identity),
                settings,
                correction: CorrectionFiles::default(),
                mirror: Mirroring::default(),
            })
        })
        .collect();
    Profiles { outputs }
}

/// The text of an `outputs.toml` of `profiles`: each in order, with what it sets.
fn render(profiles: &Profiles) -> String {
    let string = |value: &str| toml::Value::String(value.to_owned()).to_string();
    let float = |value: f64| toml::Value::Float(value).to_string();
    let mut text = HEADER.to_owned();
    let table = |matcher: &HeadMatch| {
        let fields: Vec<String> = [
            ("make", &matcher.make),
            ("model", &matcher.model),
            ("serial", &matcher.serial),
            ("connector", &matcher.connector),
        ]
        .into_iter()
        .filter_map(|(key, value)| Some(format!("{key} = {}", string(value.as_deref()?))))
        .collect();
        format!("{{ {} }}", fields.join(", "))
    };
    for Profile {
        matcher,
        settings,
        correction,
        mirror,
    } in &profiles.outputs
    {
        text.push_str(&format!("\n[[output]]\nmatch = {}\n", table(matcher)));
        if let Some(enabled) = settings.enabled {
            text.push_str(&format!("enabled = {enabled}\n"));
        }
        if let Some(mode) = settings.mode {
            text.push_str(&format!("mode = \"{}\"\n", mode_name(mode)));
        }
        if let Some(mode) = settings.hdr_mode {
            text.push_str(&format!("hdr_mode = \"{}\"\n", mode_name(mode)));
        }
        if let Some(scale) = settings.scale {
            text.push_str(&format!("scale = {}\n", float(scale.as_f64())));
        }
        if let Some(position) = settings.position {
            text.push_str(&format!(
                "position = [{}, {}]\n",
                position.x(),
                position.y()
            ));
        }
        if let Some(transform) = settings.transform {
            let (name, _) = TRANSFORMS
                .iter()
                .find(|(_, known)| *known == transform)
                .expect("every transform has a name");
            text.push_str(&format!("transform = \"{name}\"\n"));
        }
        if let Some(path) = &correction.icc_profile {
            text.push_str(&format!("icc_profile = {}\n", string(path)));
        }
        if let Some(path) = &correction.lut {
            text.push_str(&format!("lut = {}\n", string(path)));
        }
        if let Some(noise) = settings.blue_noise {
            text.push_str(&format!("blue_noise = {noise}\n"));
        }
        if let Some(auto) = settings.auto_hdr {
            text.push_str(&format!("auto_hdr = {auto}\n"));
        }
        if let Some(tearing) = settings.tearing {
            text.push_str(&format!("tearing = {tearing}\n"));
        }
        if let Some(hdr) = settings.hdr {
            text.push_str(&format!("hdr = {hdr}\n"));
        }
        if let Some(sdr_10bit) = settings.sdr_10bit {
            text.push_str(&format!("sdr_10bit = {sdr_10bit}\n"));
        }
        if let Some(white) = settings.sdr_white {
            text.push_str(&format!("sdr_white = {}\n", float(white.get())));
        }
        if let Some(peak) = settings.peak {
            text.push_str(&format!("peak = {}\n", float(peak.get())));
        }
        if let Some(min) = settings.min {
            text.push_str(&format!("min = {}\n", float(min.get())));
        }
        if let Some(vrr) = settings.vrr {
            text.push_str(&format!("vrr = \"{}\"\n", vrr.name()));
        }
        if let Some(limiter) = settings.vrr_limiter {
            text.push_str(&format!("vrr_limiter = {limiter}\n"));
        }
        if let Some(max_fps_mhz) = settings.vrr_max_fps_mhz {
            text.push_str(&format!("vrr_max_fps = {}\n", hertz(max_fps_mhz)));
        }
        if let Some(headroom_mhz) = settings.vrr_headroom_mhz {
            text.push_str(&format!("vrr_headroom_hz = {}\n", hertz(headroom_mhz)));
        }
        if let Some(lfc) = settings.vrr_lfc_compensation {
            text.push_str(&format!("vrr_lfc_compensation = {lfc}\n"));
        }
        if let Some(flicker) = settings.vrr_flicker {
            text.push_str(&format!("vrr_flicker = \"{}\"\n", flicker.name()));
        }
        match &mirror.wish {
            Some(MirrorWish::Of(source)) => {
                text.push_str(&format!("mirror = {}\n", table(source)));
            }
            Some(MirrorWish::Off) => text.push_str(&format!("mirror = \"{MIRROR_OFF}\"\n")),
            None => {}
        }
        if let Some(fallback) = mirror.fallback {
            let (name, _) = MirrorFallback::NAMED
                .iter()
                .find(|(_, known)| *known == fallback)
                .expect("every fallback has a name");
            text.push_str(&format!("mirror_fallback = \"{name}\"\n"));
        }
    }
    text
}

/// `mode` as the file names it: `WIDTHxHEIGHT`, or `WIDTHxHEIGHT@HZ` with its refresh.
fn mode_name(mode: ModeSpec) -> String {
    let refresh = mode
        .refresh_mhz
        .map_or_else(String::new, |mhz| format!("@{}", hertz(mhz)));
    format!("{}x{}{refresh}", mode.width, mode.height)
}

/// A refresh in millihertz as decimal hertz, without trailing zeros (59940 is "59.94").
fn hertz(mhz: u32) -> String {
    let (whole, fraction) = (mhz / 1000, mhz % 1000);
    if fraction == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{fraction:03}")
            .trim_end_matches('0')
            .to_owned()
    }
}
