// SPDX-License-Identifier: GPL-3.0-or-later
//! What the TTY mode wants of its heads at the start (m2-plan 3.23, 3.24; M2 B4): what
//! `outputs.toml` of the configuration directory asks, under the session's command line
//! (the session's [`OutputWishes`], which the changes made while running go over, O2b).
//!
//! - Without an `outputs.toml`, kokeWM writes the first one from the defaults (every head
//!   on, in its preferred mode, side by side at scale 1, SDR), and they apply. One that
//!   cannot be read is left as it is, with a WARN, and the defaults apply.
//! - The command line wins over the file for this session only, and is never written:
//!   `--connector` drives that head alone, `--tty-scale` scales every head, and
//!   `--tty-hdr on` asks HDR of every head whose sink can show it (refused if none can), with
//!   the SDR white of its profile.
//!
//! `--tty-check` names each connected head's monitor and the `[[output]]` that applies to it
//! ([`log_identities`]; M2 B7), so that a session's `outputs.toml` can be checked against
//! the monitors before the session drives them.

use std::path::Path;

use koke_geom::Scale120;

use super::color::{ColorChoiceError, HdrMode, OutputColorChoice, choose};
use super::outputs::HeadFacts;
use crate::app::entry::{LaunchError, LaunchErrorKind};
use crate::app::profiles::{OutputSettings, OutputWishes, Overrides, Profiles, file, resolve};
use crate::backend::tty::error::TtyError;
use crate::backend::tty::output_choice::{ConnectorFacts, choose_output};
use crate::output::configure::{ColorOverrides, Head};

/// The WARN of an `outputs.toml` that cannot be read.
pub(crate) const UNREADABLE: &str = "outputs.toml cannot be read; the defaults apply";

/// What the session's command line asks of the heads.
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct SessionFlags<'a> {
    /// `--connector`: the one head to drive.
    pub(crate) connector: Option<&'a str>,
    /// `--tty-scale`.
    pub(crate) scale: Option<Scale120>,
    /// `--tty-hdr on`.
    pub(crate) hdr: bool,
}

/// What the app wants of `heads` (the connected ones of `facts`) at the start: `dir`'s
/// `outputs.toml` (written first when there is none), under `flags`. Fails for a
/// `--connector` that names no connected head, and for `--tty-hdr on` when no head can show
/// HDR.
pub(crate) fn wanted(
    facts: &[HeadFacts],
    heads: &[Head],
    dir: Option<&Path>,
    flags: &SessionFlags<'_>,
) -> Result<OutputWishes, LaunchError> {
    let profiles = dir.map_or_else(Profiles::default, |dir| profiles_of(dir, heads));
    let connected: Vec<&HeadFacts> = facts.iter().filter(|f| f.connector.connected).collect();
    if let Some(name) = flags.connector {
        let connectors: Vec<ConnectorFacts> = facts.iter().map(|f| f.connector.clone()).collect();
        choose_output(&connectors, Some(name))
            .map_err(|e| LaunchErrorKind::Tty(TtyError::Output(e)))?;
    }
    let targeted = |f: &&&HeadFacts| flags.connector.is_none_or(|name| name == f.connector.name);
    if flags.hdr && !connected.iter().filter(targeted).any(|f| shows_hdr(f)) {
        let refusal = connected
            .iter()
            .find(targeted)
            .and_then(|f| hdr_choice(f).err())
            .unwrap_or(ColorChoiceError::NoHdrSink);
        return Err(LaunchErrorKind::Color(refusal).into());
    }
    Ok(OutputWishes::new(
        dir.map(Path::to_path_buf),
        profiles,
        session_overrides(facts, flags),
    ))
}

/// What the session's command line `flags` asks of the connected heads of `facts`, for this
/// session only.
fn session_overrides(facts: &[HeadFacts], flags: &SessionFlags<'_>) -> Overrides {
    let mut overrides = Overrides::default();
    for f in facts.iter().filter(|f| f.connector.connected) {
        overrides.set(f.identity.clone(), session_settings(f, flags));
    }
    overrides
}

/// What the session's command line `flags` asks of the head of `facts`. Also for the heads
/// that come later (`hotplug`).
pub(crate) fn session_settings(facts: &HeadFacts, flags: &SessionFlags<'_>) -> OutputSettings {
    OutputSettings {
        enabled: flags.connector.map(|name| name == facts.connector.name),
        scale: flags.scale,
        hdr: (flags.hdr && shows_hdr(facts)).then_some(true),
        ..OutputSettings::default()
    }
}

/// The profiles of `dir`'s `outputs.toml` before the heads are known; none where there is no
/// file, or one that cannot be read (which [`wanted`] warns of).
pub(crate) fn saved_profiles(dir: Option<&Path>) -> Profiles {
    dir.and_then(|dir| file::load(dir).ok().flatten())
        .unwrap_or_default()
}

/// The profiles of `dir`'s `outputs.toml`; none (the defaults) when it cannot be read (a
/// WARN), or when there is none, which is then written from the defaults of `heads`.
fn profiles_of(dir: &Path, heads: &[Head]) -> Profiles {
    match file::load(dir) {
        Ok(Some(profiles)) => profiles,
        Ok(None) => {
            let defaults = resolve(heads, &Profiles::default(), &Overrides::default());
            match file::write_first(dir, heads, &defaults) {
                Ok(true) => {
                    tracing::info!(dir = %dir.display(), "outputs.toml written from the defaults");
                }
                Ok(false) => {}
                Err(e) => tracing::warn!(%e, "the first outputs.toml cannot be written"),
            }
            Profiles::default()
        }
        Err(e) => {
            tracing::warn!(%e, "{UNREADABLE}");
            Profiles::default()
        }
    }
}

/// The INFO naming a connected head's monitor at `--tty-check`.
pub(crate) const IDENTIFIED: &str = "output identity";

/// Logs each connected head of `facts` for `--tty-check`: the monitor its EDID names and
/// which `[[output]]` of `dir`'s `outputs.toml` applies to it (`profile`, from 1, or `none`).
/// Reads the file and writes none; one that cannot be read is a WARN, as at a session's
/// start.
pub(crate) fn log_identities(facts: &[HeadFacts], dir: Option<&Path>) {
    let profiles = match dir.map(file::load) {
        Some(Ok(Some(profiles))) => profiles,
        Some(Err(e)) => {
            tracing::warn!(%e, "{UNREADABLE}");
            Profiles::default()
        }
        Some(Ok(None)) | None => Profiles::default(),
    };
    for f in facts.iter().filter(|f| f.connector.connected) {
        let identity = &f.identity;
        let profile = profiles
            .matching(identity)
            .map_or_else(|| "none".to_owned(), |index| (index + 1).to_string());
        tracing::info!(
            connector = %f.connector.name,
            make = identity.make.as_str(),
            model = identity.model.as_str(),
            serial = identity.serial.as_str(),
            %profile,
            "{IDENTIFIED}"
        );
    }
}

/// The HDR choice of the head of `facts`, or why its sink cannot show HDR.
fn hdr_choice(facts: &HeadFacts) -> Result<OutputColorChoice, ColorChoiceError> {
    choose(HdrMode::On, facts.sink.as_ref(), ColorOverrides::default())
}

/// Whether the head of `facts` can show HDR.
fn shows_hdr(facts: &HeadFacts) -> bool {
    hdr_choice(facts).is_ok()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use koke_color::Nits;
    use koke_geom::Scale120;

    use super::{SessionFlags, wanted};
    use crate::app::profiles::file::load;
    use crate::app::tty::outputs::{HeadFacts, TtyHeads};
    use crate::output::configure::{ColorOverrides, DesiredColor, DesiredOutputs, HeadId};
    use crate::testkit::fake_color_kms::dp2_sink;
    use crate::testkit::fake_tty::{dp2_connector, dp4_connector, hdmi_a2_connector};
    use crate::testkit::log_capture::capture;

    const HDMI: HeadId = HeadId(548);
    const DP2: HeadId = HeadId(521);
    const DP4: HeadId = HeadId(535);

    /// This machine's three heads, without EDIDs (each told apart by its connector), DP-2
    /// with its HDR sink.
    fn desk() -> Vec<HeadFacts> {
        let mut dp2 = HeadFacts::read(dp2_connector(), None);
        dp2.sink = Some(dp2_sink());
        vec![
            HeadFacts::read(hdmi_a2_connector(), None),
            dp2,
            HeadFacts::read(dp4_connector(), None),
        ]
    }

    fn wanted_of(dir: Option<&Path>, flags: &SessionFlags<'_>) -> DesiredOutputs {
        let facts = desk();
        let heads = TtyHeads::new(&facts);
        wanted(&facts, heads.heads(), dir, flags)
            .expect("what the app wants")
            .desired(heads.heads())
    }

    fn enabled(desired: &DesiredOutputs, head: HeadId) -> bool {
        desired.get(head).is_some_and(|o| o.enabled)
    }

    #[test]
    fn the_outputs_toml_turns_a_head_off_and_scales_and_places_another() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("outputs.toml"),
            "[[output]]\nmatch = { connector = \"HDMI-A-2\" }\nenabled = false\n\n\
             [[output]]\nmatch = { connector = \"DP-2\" }\nscale = 1.5\nposition = [0, 0]\n\
             hdr = true\n\n\
             [[output]]\nmatch = { connector = \"DP-4\" }\nposition = [2560, 360]\nsdr_10bit = true\n",
        )
        .unwrap();

        let desired = wanted_of(Some(dir.path()), &SessionFlags::default());

        assert!(!enabled(&desired, HDMI));
        let dp2 = desired.get(DP2).expect("DP-2");
        assert_eq!(dp2.scale, Scale120::from_f64_rounded(1.5).unwrap());
        assert_eq!(dp2.color, DesiredColor::Hdr(ColorOverrides::default()));
        let dp4 = desired.get(DP4).expect("DP-4");
        assert_eq!(dp4.color, DesiredColor::Sdr10);
        assert_eq!((dp4.position.x(), dp4.position.y()), (2560, 360));
    }

    /// The first `outputs.toml` asks for the defaults, whatever the command line asks.
    #[test]
    fn without_an_outputs_toml_the_first_is_written_from_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let flags = SessionFlags {
            scale: Some(Scale120::from_f64_rounded(2.0).unwrap()),
            ..SessionFlags::default()
        };

        let desired = wanted_of(Some(dir.path()), &flags);

        assert_eq!(desired.get(DP2).expect("DP-2").scale.as_f64(), 2.0);
        let written = load(dir.path())
            .expect("readable")
            .expect("outputs.toml was written");
        assert_eq!(written.outputs.len(), 3);
        assert!(
            written
                .outputs
                .iter()
                .all(|p| p.settings.scale == Some(Scale120::ONE)),
            "{written:?}"
        );
    }

    #[test]
    fn an_outputs_toml_that_cannot_be_read_is_left_and_the_defaults_apply() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("outputs.toml");
        std::fs::write(&path, "[[output]]\nmatch = {}\n").unwrap();

        let (desired, log) = capture(|| wanted_of(Some(dir.path()), &SessionFlags::default()));

        assert!(enabled(&desired, HDMI) && enabled(&desired, DP2) && enabled(&desired, DP4));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[[output]]\nmatch = {}\n"
        );
        assert_eq!(log.lines(super::UNREADABLE).len(), 1, "{log:?}");
    }

    #[test]
    fn without_a_configuration_directory_nothing_is_written() {
        let desired = wanted_of(None, &SessionFlags::default());

        assert!(enabled(&desired, HDMI) && enabled(&desired, DP2) && enabled(&desired, DP4));
    }

    #[test]
    fn the_connector_flag_drives_that_head_alone() {
        let flags = SessionFlags {
            connector: Some("DP-4"),
            ..SessionFlags::default()
        };

        let desired = wanted_of(None, &flags);

        assert!(!enabled(&desired, HDMI));
        assert!(!enabled(&desired, DP2));
        assert!(enabled(&desired, DP4));
        let facts = desk();
        let heads = TtyHeads::new(&facts);
        let unknown = SessionFlags {
            connector: Some("DP-9"),
            ..SessionFlags::default()
        };
        let refused = wanted(&facts, heads.heads(), None, &unknown).unwrap_err();
        assert!(refused.to_string().contains("DP-9"), "{refused}");
    }

    /// `--tty-hdr on` asks HDR of the heads that can show it, with the SDR white of their
    /// profiles.
    #[test]
    fn hdr_on_the_command_line_is_asked_of_the_heads_that_can_show_it() {
        let white = Nits::new(120.0).unwrap();
        let flags = SessionFlags {
            hdr: true,
            ..SessionFlags::default()
        };
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("outputs.toml"),
            "[[output]]\nmatch = { connector = \"DP-2\" }\nsdr_white = 120\n",
        )
        .unwrap();

        let desired = wanted_of(Some(dir.path()), &flags);

        assert_eq!(
            desired.get(DP2).expect("DP-2").color,
            DesiredColor::Hdr(ColorOverrides {
                reference_white: Some(white),
                ..ColorOverrides::default()
            })
        );
        assert_eq!(
            desired.get(HDMI).expect("HDMI-A-2").color,
            DesiredColor::Sdr
        );
        let facts = vec![HeadFacts::read(hdmi_a2_connector(), None)];
        let heads = TtyHeads::new(&facts);
        let refused = wanted(&facts, heads.heads(), None, &flags).unwrap_err();
        assert!(
            refused
                .to_string()
                .starts_with("cannot drive the output in HDR as asked"),
            "{refused}"
        );
    }

    fn edid(connector: &str) -> Vec<u8> {
        let path = format!(
            "{}/tests/fixtures/edid/{connector}.bin",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    /// `--tty-check` names each connected head's monitor by its EDID and the `[[output]]`
    /// (from 1) that applies to it, or `none`; it writes no `outputs.toml`.
    #[test]
    fn the_check_names_each_connected_monitor_and_its_profile() {
        let mut gone = dp4_connector();
        gone.name = "DP-1".into();
        gone.connected = false;
        let facts = vec![
            HeadFacts::read(hdmi_a2_connector(), Some(&edid("HDMI-A-2"))),
            HeadFacts::read(dp2_connector(), Some(&edid("DP-2"))),
            HeadFacts::read(gone, None),
            HeadFacts::read(dp4_connector(), Some(&edid("DP-4"))),
        ];
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("outputs.toml"),
            "[[output]]\nmatch = { connector = \"DP-4\" }\n\n\
             [[output]]\nmatch = { connector = \"DP-2\" }\n\n\
             [[output]]\nmatch = { make = \"IOC\", model = \"27M2V\", serial = \
             \"MASKEDSERIAL2\" }\nscale = 1.5\n",
        )
        .unwrap();

        let ((), log) = capture(|| super::log_identities(&facts, Some(dir.path())));

        let lines = log.lines(super::IDENTIFIED);
        let named: Vec<Vec<(&str, &str)>> = lines
            .iter()
            .map(|e| {
                ["connector", "make", "model", "serial", "profile"]
                    .map(|f| (f, e.field(f).unwrap_or("(none)")))
                    .into()
            })
            .collect();
        assert_eq!(
            named,
            [
                [
                    ("connector", "HDMI-A-2"),
                    ("make", "ONK"),
                    ("model", "HTX-22HDX"),
                    ("serial", ""),
                    ("profile", "none"),
                ],
                [
                    ("connector", "DP-2"),
                    ("make", "IOC"),
                    ("model", "27M2V"),
                    ("serial", "MASKEDSERIAL2"),
                    ("profile", "3"),
                ],
                [
                    ("connector", "DP-4"),
                    ("make", "BNQ"),
                    ("model", "BenQ GW2480"),
                    ("serial", "MASKEDSERIAL4"),
                    ("profile", "1"),
                ],
            ]
        );
        assert!(log.at_or_above(tracing::Level::WARN).is_empty(), "{log:?}");

        let empty = tempfile::tempdir().unwrap();
        let ((), log) = capture(|| super::log_identities(&facts, Some(empty.path())));
        let profiles: Vec<Option<&str>> = log
            .lines(super::IDENTIFIED)
            .iter()
            .map(|e| e.field("profile"))
            .collect();
        assert_eq!(profiles, [Some("none"); 3]);
        assert!(
            !empty.path().join("outputs.toml").exists(),
            "the check writes no outputs.toml"
        );
        let ((), log) = capture(|| super::log_identities(&facts, None));
        assert_eq!(log.lines(super::IDENTIFIED).len(), 3);
    }

    /// An `outputs.toml` the check cannot read is named (WARN), as the session would.
    #[test]
    fn the_check_warns_of_an_unreadable_outputs_toml() {
        let facts = desk();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("outputs.toml"), "[[output]]\nmatch = {}\n").unwrap();

        let ((), log) = capture(|| super::log_identities(&facts, Some(dir.path())));

        assert_eq!(log.lines(super::UNREADABLE).len(), 1, "{log:?}");
        assert_eq!(log.lines(super::IDENTIFIED).len(), 3, "{log:?}");
    }
}
