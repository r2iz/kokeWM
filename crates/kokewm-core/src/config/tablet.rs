// SPDX-License-Identifier: GPL-3.0-or-later
//! `[input.tablet]`: where the drawing tablets are on the desktop, and what their tools do
//! where they stand in for the pointer (ADR-043).

use serde::Deserialize;

use super::Problem;
use crate::input::tablet::PenButtons;
use crate::input::tablet::mapping::Fit;

/// `[input.tablet]`, for every tablet that no `[[input.device]]` sets otherwise.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub(crate) struct TabletConfig {
    /// What the tablet spans: `auto` (a pen display its own monitor where kokeWM is sure
    /// which that is, else every output), `layout` (every output), `focused` (the output of
    /// the window with the focus), or an output by its connector's name (every output while it
    /// is away).
    pub(crate) output: String,
    /// The part of the tablet in use: x, y, width and height, as fractions of the tablet.
    pub(crate) area: [f64; 4],
    /// Cut the part in use to the shape of what it spans, so that a circle stays one.
    pub(crate) keep_aspect: bool,
    /// The tablet lies the other way round.
    pub(crate) left_handed: bool,
    /// The pressures sent as none and as full, as fractions of the tablet's own.
    pub(crate) pressure_range: [f64; 2],
    /// The tool moves the cursor as a mouse does (by default only a tablet's mouse does).
    pub(crate) relative: Option<bool>,
    /// The tablet is a display that turns with its output (by default as the kernel says).
    pub(crate) display: Option<bool>,
    /// The pointer buttons a pen's first, second and third button stand for, where the
    /// application does not take the tablet itself.
    pub(crate) buttons: [PenButton; 3],
}

/// The settings an `[[input.device]]` gives a tablet, by the keys of `[input.tablet]`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub(crate) struct TabletOptions {
    /// What the tablet spans.
    output: Option<String>,
    /// The part of the tablet in use: x, y, width and height, as fractions of the tablet.
    area: Option<[f64; 4]>,
    /// Cut the part in use to the shape of what it spans.
    keep_aspect: Option<bool>,
    /// The tablet lies the other way round.
    left_handed: Option<bool>,
    /// The pressures sent as none and as full, as fractions of the tablet's own.
    pressure_range: Option<[f64; 2]>,
    /// The tool moves the cursor as a mouse does.
    relative: Option<bool>,
    /// The tablet is a display that turns with its output.
    display: Option<bool>,
    /// The pointer buttons a pen's first, second and third button stand for.
    buttons: Option<[PenButton; 3]>,
}

impl TabletOptions {
    /// `below` with these settings over it.
    pub(super) fn over(&self, below: TabletConfig) -> TabletConfig {
        TabletConfig {
            output: self.output.clone().unwrap_or(below.output),
            area: self.area.unwrap_or(below.area),
            keep_aspect: self.keep_aspect.unwrap_or(below.keep_aspect),
            left_handed: self.left_handed.unwrap_or(below.left_handed),
            pressure_range: self.pressure_range.unwrap_or(below.pressure_range),
            relative: self.relative.or(below.relative),
            display: self.display.or(below.display),
            buttons: self.buttons.unwrap_or(below.buttons),
        }
    }

    /// Checks the values, whose table is at `path`.
    pub(super) fn validate(&self, path: &str, problems: &mut Vec<Problem>) {
        let mut invalid = |key: &str, message: &str| {
            problems.push(Problem {
                path: format!("{path}.{key}"),
                message: message.into(),
            });
        };
        if self.output.as_deref() == Some("") {
            invalid(
                "output",
                "expected \"auto\", \"layout\", \"focused\" or an output's name",
            );
        }
        // NaN is in no range.
        let part = |from: f64, size: f64| {
            (0.0..1.0).contains(&from) && size > 0.0 && from + size <= 1.0 + 1e-9
        };
        if self
            .area
            .is_some_and(|[x, y, w, h]| !(part(x, w) && part(y, h)))
        {
            invalid(
                "area",
                "expected x, y, width and height within the tablet (0 to 1), not empty",
            );
        }
        if self
            .pressure_range
            .is_some_and(|[low, high]| !((0.0..1.0).contains(&low) && high > low && high <= 1.0))
        {
            invalid(
                "pressure_range",
                "expected two rising pressures from 0 to 1",
            );
        }
    }
}

/// A pointer button for a pen's button.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
pub(crate) enum PenButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
    None,
}

impl PenButton {
    fn word(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Middle => "middle",
            Self::Back => "back",
            Self::Forward => "forward",
            Self::None => "none",
        }
    }
}

impl Default for TabletConfig {
    fn default() -> Self {
        Self {
            output: "auto".into(),
            area: [0.0, 0.0, 1.0, 1.0],
            keep_aspect: false,
            left_handed: false,
            pressure_range: [0.0, 1.0],
            relative: None,
            display: None,
            buttons: [PenButton::Right, PenButton::Middle, PenButton::Back],
        }
    }
}

impl TabletConfig {
    pub(crate) fn fit(&self) -> Fit {
        Fit {
            area: self.area,
            keep_aspect: self.keep_aspect,
            left_handed: self.left_handed,
        }
    }

    /// The pointer buttons of a pen's buttons, as evdev codes.
    pub(crate) fn pen_buttons(&self) -> PenButtons {
        self.buttons.map(|button| match button {
            PenButton::Left => Some(0x110),
            PenButton::Right => Some(0x111),
            PenButton::Middle => Some(0x112),
            // BTN_SIDE and BTN_EXTRA, as mice have them.
            PenButton::Back => Some(0x113),
            PenButton::Forward => Some(0x114),
            PenButton::None => None,
        })
    }

    /// Its keys and values as `config.toml` has them, without those left to the tablet.
    pub(crate) fn written(&self) -> Vec<(&'static str, String)> {
        let flag = |on: bool| Some(on.to_string());
        [
            ("output", Some(toml::Value::from(&*self.output).to_string())),
            ("area", Some(format!("{:?}", self.area))),
            ("keep_aspect", flag(self.keep_aspect)),
            ("left_handed", flag(self.left_handed)),
            ("pressure_range", Some(format!("{:?}", self.pressure_range))),
            ("relative", self.relative.and_then(flag)),
            ("display", self.display.and_then(flag)),
            (
                "buttons",
                Some(format!("{:?}", self.buttons.map(PenButton::word))),
            ),
        ]
        .into_iter()
        .filter_map(|(key, value)| Some((key, value?)))
        .collect()
    }

    pub(super) fn validate(&self, problems: &mut Vec<Problem>) {
        let given = TabletOptions {
            output: Some(self.output.clone()),
            area: Some(self.area),
            pressure_range: Some(self.pressure_range),
            ..TabletOptions::default()
        };
        given.validate("input.tablet", problems);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ConfigError, parse};

    #[test]
    fn without_a_section_a_tablet_finds_its_place_itself() {
        let config = parse("").expect("valid").input.tablet;
        assert_eq!(config, TabletConfig::default());
        assert_eq!(config.output, "auto");
        assert_eq!(
            config.pen_buttons(),
            [Some(0x111), Some(0x112), Some(0x113)]
        );
    }

    #[test]
    fn a_whole_section_is_read() {
        let config = parse(
            "[input.tablet]\noutput = 'DP-2'\narea = [0, 0.25, 0.5, 0.5]\nkeep_aspect = true\n\
             left_handed = true\npressure_range = [0.1, 0.8]\nrelative = false\ndisplay = true\n\
             buttons = ['middle', 'none', 'forward']",
        )
        .expect("valid")
        .input
        .tablet;
        assert_eq!(
            config,
            TabletConfig {
                output: "DP-2".into(),
                area: [0.0, 0.25, 0.5, 0.5],
                keep_aspect: true,
                left_handed: true,
                pressure_range: [0.1, 0.8],
                relative: Some(false),
                display: Some(true),
                buttons: [PenButton::Middle, PenButton::None, PenButton::Forward],
            }
        );
        assert_eq!(config.pen_buttons(), [Some(0x112), None, Some(0x114)]);
    }

    /// What the list of the devices shows can be written into `config.toml`.
    #[test]
    fn the_settings_are_written_as_they_are_read() {
        let config = TabletConfig {
            output: "an \"odd\" name".into(),
            area: [0.0, 0.25, 0.5, 0.5],
            left_handed: true,
            relative: Some(false),
            buttons: [PenButton::Left, PenButton::None, PenButton::Forward],
            ..TabletConfig::default()
        };
        let text: String = (config.written().iter())
            .map(|(key, value)| format!("{key} = {value}\n"))
            .collect();
        let read = parse(&format!("[input.tablet]\n{text}")).expect("its own words");
        assert_eq!(read.input.tablet, config, "{text}");
        assert!(!text.contains("display"), "{text}");
    }

    #[test]
    fn what_no_tablet_can_do_is_refused_by_its_key() {
        for (line, key) in [
            ("output = ''", "output"),
            ("area = [0, 0, 0, 1]", "area"),
            ("area = [0.5, 0, 0.6, 1]", "area"),
            ("area = [-0.1, 0, 0.5, 1]", "area"),
            ("area = [0, 0, nan, 1]", "area"),
            ("area = [0, 0, 1, inf]", "area"),
            ("pressure_range = [0.5, 0.5]", "pressure_range"),
            ("pressure_range = [nan, 1]", "pressure_range"),
            ("pressure_range = [0, 1.5]", "pressure_range"),
        ] {
            let Err(ConfigError::Invalid(problems)) = parse(&format!("[input.tablet]\n{line}"))
            else {
                panic!("{line} was taken");
            };
            let paths: Vec<_> = problems.iter().map(|p| p.path.as_str()).collect();
            assert_eq!(paths, [format!("input.tablet.{key}")], "{line}");
        }
        for line in [
            "area = [0, 0, 1]",
            "buttons = ['up', 'none', 'none']",
            "x = 1",
        ] {
            assert!(parse(&format!("[input.tablet]\n{line}")).is_err(), "{line}");
        }
    }
}
