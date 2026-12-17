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

use koke_color::Nits;
use koke_geom::{GlobalLogical, Point, Scale120, ScaleError, Transform};
use koke_timing::FlickerPolicyMode;
use serde::Deserialize;

use super::{HeadMatch, ModeSpec, OutputSettings, Profile, Profiles};
use crate::app::tty::color::{MIN_RANGE, PEAK_RANGE, REFERENCE_WHITE_RANGE};
use crate::output::configure::{ColorOverrides, DesiredColor, DesiredOutputs, Head};
use crate::output::vrr::VrrMode;

/// The file's name in the configuration directory.
pub(crate) const FILE_NAME: &str = "outputs.toml";

/// How many symlinks a chain to the file may have (Linux's `MAXSYMLINKS`).
const LINK_LIMIT: usize = 40;

/// How far from the origin a position may be, in logical pixels.
const POSITION_LIMIT: i32 = 1_000_000;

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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(default)]
    output: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    #[serde(rename = "match")]
    matcher: Match,
    enabled: Option<bool>,
    mode: Option<String>,
    hdr_mode: Option<String>,
    scale: Option<f64>,
    position: Option<[i32; 2]>,
    transform: Option<String>,
    hdr: Option<bool>,
    sdr_10bit: Option<bool>,
    auto_hdr: Option<bool>,
    blue_noise: Option<bool>,
    tearing: Option<bool>,
    sdr_white: Option<f64>,
    peak: Option<f64>,
    min: Option<f64>,
    vrr: Option<String>,
    vrr_limiter: Option<bool>,
    vrr_max_fps: Option<f64>,
    vrr_headroom_hz: Option<f64>,
    vrr_lfc_compensation: Option<bool>,
    vrr_flicker: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Match {
    make: Option<String>,
    model: Option<String>,
    serial: Option<String>,
    connector: Option<String>,
}

impl Profiles {
    /// Reads the text of an `outputs.toml`, refusing unknown keys and values out of range.
    pub(crate) fn parse(text: &str) -> Result<Self, ProfilesError> {
        let document: Document = toml::from_str(text)?;
        let outputs = document
            .output
            .into_iter()
            .enumerate()
            .map(|(index, entry)| {
                entry
                    .profile()
                    .map_err(|problem| ProfilesError::Entry { index, problem })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { outputs })
    }
}

impl Entry {
    fn profile(self) -> Result<Profile, EntryProblem> {
        let Match {
            make,
            model,
            serial,
            connector,
        } = self.matcher;
        let matcher = HeadMatch {
            make,
            model,
            serial,
            connector,
        };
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
                .map(|hz| hz_to_mhz(hz, 1.0..=1000.0).ok_or(EntryProblem::VrrMaxFps(hz)))
                .transpose()?,
            vrr_headroom_mhz: self
                .vrr_headroom_hz
                .map(|hz| hz_to_mhz(hz, 0.0..=60.0).ok_or(EntryProblem::VrrHeadroom(hz)))
                .transpose()?,
            vrr_lfc_compensation: self.vrr_lfc_compensation,
            vrr_flicker: self
                .vrr_flicker
                .map(|name| {
                    FlickerPolicyMode::from_name(&name).ok_or(EntryProblem::VrrFlicker(name))
                })
                .transpose()?,
        };
        Ok(Profile { matcher, settings })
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
#   vrr        off, on-demand (VRR while a fullscreen window, a game or a [[vrr.rule]] of
#              config.toml asks for it; the default) or always
#   tearing    true to opt in to atomic async page flips for eligible fullscreen surfaces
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
    for Profile { matcher, settings } in &profiles.outputs {
        let fields: Vec<String> = [
            ("make", &matcher.make),
            ("model", &matcher.model),
            ("serial", &matcher.serial),
            ("connector", &matcher.connector),
        ]
        .into_iter()
        .filter_map(|(key, value)| Some(format!("{key} = {}", string(value.as_deref()?))))
        .collect();
        text.push_str(&format!(
            "\n[[output]]\nmatch = {{ {} }}\n",
            fields.join(", ")
        ));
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
