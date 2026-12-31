// SPDX-License-Identifier: GPL-3.0-or-later
//! `[input.touch]`: which touch screens are used, and where they are on the desktop (ADR-050).
//! The gestures on them are of all the screens (`super::gestures`).

use serde::Deserialize;

use super::gestures::{ScreenGestures, ScreenSettings};
use super::{Problem, wire};

/// What a touch screen is set to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TouchConfig {
    /// Whether its fingers are used.
    pub(crate) enabled: bool,
    /// What it spans: see [`Settings::output`].
    pub(crate) output: String,
}

/// `[input.touch]` as written: for every touch screen that no `[[input.device]]` sets
/// otherwise.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "Touch"))]
#[serde(default, deny_unknown_fields)]
pub(super) struct Settings {
    /// Use the fingers on the screen.
    enabled: bool,
    /// What the screen spans: `auto` (its own monitor where kokeWM is sure which that is, else
    /// the built-in panel, else the only monitor that may be, else every output), `layout`
    /// (every output), `focused` (the output of the window with the focus), or an output by its
    /// connector's name. While its monitor is off or not connected, its fingers do nothing.
    output: String,
    #[serde(deserialize_with = "wire::table")]
    gestures: ScreenSettings,
}

impl Default for Settings {
    fn default() -> Self {
        let TouchConfig { enabled, output } = TouchConfig::default();
        Self {
            enabled,
            output,
            gestures: ScreenSettings::default(),
        }
    }
}

impl Settings {
    pub(super) fn into_config(self, problems: &mut Vec<Problem>) -> (TouchConfig, ScreenGestures) {
        let given = TouchOptions {
            enabled: Some(self.enabled),
            output: Some(self.output),
        };
        given.validate("input.touch", problems);
        let gestures = self.gestures.into_config(problems);
        (given.over(TouchConfig::default()), gestures)
    }
}

/// The settings an `[[input.device]]` gives a touch screen, by the keys of `[input.touch]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub(crate) struct TouchOptions {
    /// Use the fingers on the screen.
    enabled: Option<bool>,
    /// What the screen spans.
    output: Option<String>,
}

impl TouchOptions {
    /// `below` with these settings over it.
    pub(super) fn over(&self, below: TouchConfig) -> TouchConfig {
        TouchConfig {
            enabled: self.enabled.unwrap_or(below.enabled),
            output: self.output.clone().unwrap_or(below.output),
        }
    }

    /// Checks the values, whose table is at `path`.
    pub(super) fn validate(&self, path: &str, problems: &mut Vec<Problem>) {
        if self.output.as_deref() == Some("") {
            problems.push(Problem {
                path: format!("{path}.output"),
                message: "expected \"auto\", \"layout\", \"focused\" or an output's name".into(),
            });
        }
    }
}

impl Default for TouchConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            output: "auto".into(),
        }
    }
}

impl TouchConfig {
    /// Its keys and values as `config.toml` has them.
    pub(crate) fn written(&self) -> Vec<(&'static str, String)> {
        vec![
            ("enabled", self.enabled.to_string()),
            ("output", toml::Value::from(&*self.output).to_string()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::TouchConfig;
    use crate::config::{ConfigError, parse};

    #[test]
    fn a_touch_screen_is_used_and_finds_its_place_itself() {
        let config = parse("").expect("valid").input.touch;
        assert_eq!(config, TouchConfig::default());
        assert!(config.enabled);
        assert_eq!(config.output, "auto");
    }

    /// What the list of the devices shows can be written into `config.toml`.
    #[test]
    fn the_settings_are_written_as_they_are_read() {
        let config = TouchConfig {
            enabled: false,
            output: "an \"odd\" name".into(),
        };
        let text: String = (config.written().iter())
            .map(|(key, value)| format!("{key} = {value}\n"))
            .collect();
        let read = parse(&format!("[input.touch]\n{text}")).expect("its own words");
        assert_eq!(read.input.touch, config, "{text}");
    }

    #[test]
    fn an_output_without_a_name_is_refused_by_its_key() {
        let Err(ConfigError::Invalid(problems)) = parse("[input.touch]\noutput = ''") else {
            panic!("it was taken");
        };
        let paths: Vec<_> = problems.iter().map(|p| p.path.as_str()).collect();
        assert_eq!(paths, ["input.touch.output"]);
        assert!(parse("[input.touch]\narea = [0, 0, 1, 1]").is_err());
    }
}
