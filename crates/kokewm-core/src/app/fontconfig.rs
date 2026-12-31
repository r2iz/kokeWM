// SPDX-License-Identifier: GPL-3.0-or-later
//! Asks fontconfig which faces set a style, in its order (ADR-031 decision 20): what
//! `fc-match -s` lists, so that the decorations' texts follow the user's fonts.conf as other
//! programs' do. The command is run and waited for on the text worker's thread, a style at a
//! time.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt as _;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::time::Duration;

use koke_text::{FontFace, FontMatcher, FontQuery, MatchError};
use koke_time::Clock as _;

use super::clock::MonotonicClock;
use super::launch::helper_command::{HelperError, run_helper};

const FC_MATCH: &str = "fc-match";
/// How long the command may take: tens of ms, but 1 to 2 s when fontconfig has the caches of
/// thousands of fonts to make. The session's end waits for one that runs.
const TIMEOUT: Duration = Duration::from_secs(5);
/// A line for each face; the file last, since its name may hold a tab.
const FORMAT: &str = "%{index}\t%{weight}\t%{file}\n";

/// The faces fontconfig chooses with the configuration of kokeWM's environment.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fontconfig;

impl FontMatcher for Fontconfig {
    fn faces(&self, query: &FontQuery) -> Result<Vec<FontFace>, MatchError> {
        faces_in(query, std::env::vars_os()).map_err(MatchError::new)
    }
}

#[derive(Debug, thiserror::Error)]
enum FcMatchError {
    #[error("{FC_MATCH} did not run: {0}")]
    Run(#[from] HelperError),
    #[error("{FC_MATCH} failed ({status}): {message}")]
    Failed { status: ExitStatus, message: String },
}

/// [`Fontconfig`]'s faces with exactly the variables `env` as the command's environment.
fn faces_in(
    query: &FontQuery,
    env: impl IntoIterator<Item = (OsString, OsString)>,
) -> Result<Vec<FontFace>, FcMatchError> {
    let argv = [FC_MATCH, "-s", "-f", FORMAT, "--", &pattern(query)].map(OsString::from);
    let deadline = MonotonicClock
        .now()
        .checked_add(TIMEOUT)
        .expect("a deadline within the monotonic clock's range");
    let ran = run_helper(&argv, env, deadline)?;
    let message = String::from_utf8_lossy(&ran.stderr).trim().to_owned();
    if !ran.status.success() {
        let status = ran.status;
        return Err(FcMatchError::Failed { status, message });
    }
    if !message.is_empty() {
        tracing::debug!(message, "{FC_MATCH} said");
    }
    Ok((ran.stdout.split(|&b| b == b'\n'))
        .filter_map(|line| face(line, query.weight))
        .collect())
}

/// `query` as a fontconfig pattern.
fn pattern(query: &FontQuery) -> String {
    let families: Vec<String> = query.families.iter().map(|name| escaped(name)).collect();
    format!(
        "{}:lang={}:weight={}:scalable=true",
        families.join(","),
        escaped(&query.language),
        to_fontconfig(query.weight)
    )
}

/// `name` with the characters that end a name or a value in a pattern escaped.
fn escaped(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if matches!(c, '\\' | '-' | ':' | ',' | '=') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The face a line of [`FORMAT`] names; none for another line. A face without one weight
/// (a variable font's range) is set at the one `asked` for.
fn face(line: &[u8], asked: u16) -> Option<FontFace> {
    let mut fields = line.splitn(3, |&b| b == b'\t');
    let mut field = || fields.next().filter(|field| !field.is_empty());
    let (index, weight, path) = (field()?, field()?, field()?);
    let number = |field| std::str::from_utf8(field).ok();
    let index: u32 = number(index)?.parse().ok()?;
    let weight = number(weight).and_then(|weight| weight.parse().ok());
    Some(FontFace {
        path: PathBuf::from(OsStr::from_bytes(path)),
        // The upper half is a variable font's named instance, whose weight is the line's.
        index: index & 0xFFFF,
        weight: weight.map_or(asked, from_fontconfig),
    })
}

/// OpenType's weights and fontconfig's (`FcWeightFromOpenTypeDouble`), both linear between.
const WEIGHTS: [(f64, f64); 11] = [
    (100.0, 0.0),
    (200.0, 40.0),
    (300.0, 50.0),
    (350.0, 55.0),
    (380.0, 75.0),
    (400.0, 80.0),
    (500.0, 100.0),
    (600.0, 180.0),
    (700.0, 200.0),
    (800.0, 205.0),
    (900.0, 210.0),
];

/// A whole number: a pattern's fraction is read by the locale's decimal point.
fn to_fontconfig(weight: u16) -> u16 {
    between(WEIGHTS, f64::from(weight)).round() as u16
}

fn from_fontconfig(weight: f64) -> u16 {
    between(WEIGHTS.map(|(opentype, own)| (own, opentype)), weight).round() as u16
}

/// The second scale's value where the first's is `value`, within the scales' ends.
fn between(scale: [(f64, f64); 11], value: f64) -> f64 {
    let value = value.clamp(scale[0].0, scale[10].0);
    let next = scale.partition_point(|&(from, _)| from < value).max(1);
    let ((from, to), (from_next, to_next)) = (scale[next - 1], scale[next]);
    to + (value - from) / (from_next - from) * (to_next - to)
}

#[cfg(test)]
mod tests;
