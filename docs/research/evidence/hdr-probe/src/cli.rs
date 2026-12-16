// SPDX-License-Identifier: GPL-3.0-or-later
//! The command line of hdr-probe.

use std::ffi::OsString;
use std::path::PathBuf;

pub(crate) const USAGE: &str = "\
usage: hdr-probe [--connector NAME] [--device PATH] [--out FILE] [--commit | --restore-sdr]
                 [--dry-run [--facts DRM_INFO_JSON]]

  (default)      Open the seat and the device, show test image 1 on the connector in SDR,
                 then TEST_ONLY Colorspace / HDR_OUTPUT_METADATA / max bpc without and with
                 ALLOW_MODESET, and restore the initial values. Run it from a VT login.
  --commit       Also switch to HDR (image 2, 8 s, about 203 cd/m2) and back (image 3, 3 s).
  --restore-sdr  Only set Colorspace Default and no HDR_OUTPUT_METADATA (emergency); a
                 named connector is reset even when it reads disconnected.
  --connector    The connector to drive (default: the first connected, in resource order).
  --device       The primary node (default: /dev/dri/card1).
  --out          Also append the log to FILE.
  --dry-run      Print the target, the initial values and every request, and send nothing.
                 Without --facts it opens the device read-only, without the seat, and only
                 while tty2 is shown and another process is the DRM master.
  --facts        Take the facts from a recorded `drm_info -j` dump instead of the device.

Exit status: 0 done and restored; 1 ended early, restored; 2 usage; 3 not restored (run
hdr-probe --restore-sdr); 4 nothing was committed because a check refused to start;
101 a panic (the restore ran while unwinding: see the log).";

/// What the probe does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Probe { commit: bool },
    RestoreSdr,
}

/// Where --dry-run takes the facts from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FactsSource {
    /// The device, opened read-only without the seat.
    Device,
    /// A recorded `drm_info -j` dump.
    Recorded(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) action: Action,
    /// `Some` for --dry-run.
    pub(crate) dry_run: Option<FactsSource>,
    pub(crate) connector: Option<String>,
    pub(crate) device: PathBuf,
    pub(crate) out: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum CliError {
    #[error("help")]
    Help,
    #[error("{0}")]
    Usage(String),
}

pub(crate) const DEFAULT_DEVICE: &str = "/dev/dri/card1";

/// Parses the arguments after the program name. Each option may be given once; a value
/// follows its option as the next argument or after `=`.
pub(crate) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Options, CliError> {
    let mut seen = Seen::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let arg = arg
            .into_string()
            .map_err(|a| usage(format!("{a:?} is not UTF-8")))?;
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => {
                (name.to_owned(), Some(OsString::from(value)))
            }
            _ => (arg, None),
        };
        let flag = |inline: Option<OsString>| match inline {
            Some(_) => Err(usage(format!("{name} takes no value"))),
            None => Ok(true),
        };
        let mut value = || {
            inline
                .clone()
                .or_else(|| args.next())
                .ok_or_else(|| usage(format!("{name} needs a value")))
        };
        match name.as_str() {
            "-h" | "--help" => return Err(CliError::Help),
            "--commit" => once(&name, &mut seen.commit, flag(inline.clone())?)?,
            "--restore-sdr" => once(&name, &mut seen.restore_sdr, flag(inline.clone())?)?,
            "--dry-run" => once(&name, &mut seen.dry_run, flag(inline.clone())?)?,
            "--connector" => {
                let connector = value()?
                    .into_string()
                    .map_err(|v| usage(format!("--connector {v:?} is not UTF-8")))?;
                once(&name, &mut seen.connector, connector)?;
            }
            "--device" => once(&name, &mut seen.device, PathBuf::from(value()?))?,
            "--out" => once(&name, &mut seen.out, PathBuf::from(value()?))?,
            "--facts" => once(&name, &mut seen.facts, PathBuf::from(value()?))?,
            _ => return Err(usage(format!("unknown argument {name:?}"))),
        }
    }
    let action = match (seen.commit, seen.restore_sdr) {
        (Some(_), Some(_)) => return Err(usage("--commit and --restore-sdr exclude each other")),
        (_, Some(_)) => Action::RestoreSdr,
        (commit, None) => Action::Probe {
            commit: commit.is_some(),
        },
    };
    let dry_run = match (seen.dry_run, seen.facts) {
        (None, Some(_)) => return Err(usage("--facts only goes with --dry-run")),
        (None, None) => None,
        (Some(_), None) => Some(FactsSource::Device),
        (Some(_), Some(path)) => Some(FactsSource::Recorded(path)),
    };
    Ok(Options {
        action,
        dry_run,
        connector: seen.connector,
        device: seen.device.unwrap_or_else(|| PathBuf::from(DEFAULT_DEVICE)),
        out: seen.out,
    })
}

/// The options given so far.
#[derive(Default)]
struct Seen {
    commit: Option<bool>,
    restore_sdr: Option<bool>,
    dry_run: Option<bool>,
    connector: Option<String>,
    device: Option<PathBuf>,
    out: Option<PathBuf>,
    facts: Option<PathBuf>,
}

/// Stores the value of option `name`, which must not have been given before.
fn once<T>(name: &str, slot: &mut Option<T>, value: T) -> Result<(), CliError> {
    match slot.replace(value) {
        Some(_) => Err(usage(format!("{name} is given twice"))),
        None => Ok(()),
    }
}

fn usage(message: impl Into<String>) -> CliError {
    CliError::Usage(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(args: &[&str]) -> Result<Options, CliError> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn no_arguments_probe_the_default_device_without_committing() {
        assert_eq!(
            parse_str(&[]),
            Ok(Options {
                action: Action::Probe { commit: false },
                dry_run: None,
                connector: None,
                device: PathBuf::from("/dev/dri/card1"),
                out: None,
            })
        );
    }

    #[test]
    fn the_session_scenarios_parse() {
        let o = parse_str(&[
            "--connector",
            "DP-2",
            "--out",
            "run/hdr-probe.log",
            "--commit",
        ])
        .unwrap();
        assert_eq!(o.action, Action::Probe { commit: true });
        assert_eq!(o.connector.as_deref(), Some("DP-2"));
        assert_eq!(o.out, Some(PathBuf::from("run/hdr-probe.log")));
        let o = parse_str(&["--restore-sdr", "--connector=DP-2"]).unwrap();
        assert_eq!(
            (o.action, o.connector.as_deref()),
            (Action::RestoreSdr, Some("DP-2"))
        );
    }

    #[test]
    fn dry_run_takes_the_facts_from_the_device_or_a_dump() {
        assert_eq!(
            parse_str(&["--dry-run"]).unwrap().dry_run,
            Some(FactsSource::Device)
        );
        let o = parse_str(&[
            "--dry-run",
            "--facts",
            "drm_info.json",
            "--device",
            "/dev/dri/card0",
        ])
        .unwrap();
        assert_eq!(
            o.dry_run,
            Some(FactsSource::Recorded(PathBuf::from("drm_info.json")))
        );
        assert_eq!(o.device, PathBuf::from("/dev/dri/card0"));
    }

    #[test]
    fn contradictions_and_unknowns_are_usage_errors() {
        for args in [
            &["--commit", "--restore-sdr"][..],
            &["--facts", "x.json"],
            &["--connector"],
            &["--bogus"],
            &["DP-2"],
            &["--commit=yes"],
        ] {
            assert!(
                matches!(parse_str(args), Err(CliError::Usage(_))),
                "{args:?}"
            );
        }
        assert_eq!(parse_str(&["--help"]), Err(CliError::Help));
        assert_eq!(parse_str(&["-h"]), Err(CliError::Help));
    }

    #[test]
    fn an_option_given_twice_is_a_usage_error() {
        for args in [
            &["--connector", "DP-2", "--connector=DP-4"][..],
            &["--commit", "--commit"],
            &["--dry-run", "--dry-run"],
        ] {
            assert!(
                matches!(parse_str(args), Err(CliError::Usage(_))),
                "{args:?}"
            );
        }
    }

    #[test]
    fn a_value_that_is_not_utf8_is_a_usage_error() {
        use std::os::unix::ffi::OsStringExt;
        let args = [
            OsString::from("--connector"),
            OsString::from_vec(vec![0xff, 0xfe]),
        ];
        assert!(matches!(parse(args), Err(CliError::Usage(_))));
    }
}
