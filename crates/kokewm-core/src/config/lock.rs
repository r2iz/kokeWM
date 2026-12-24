// SPDX-License-Identifier: GPL-3.0-or-later
//! `[lock]`: the program that locks the session, and when kokeWM starts it (ADR-024;
//! `app::locker`).

use std::time::Duration;

use garde::Validate;
use serde::Deserialize;

/// `[lock]`. Without a `command` kokeWM starts no locker, whatever the rest says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LockConfig {
    /// `command`: the locker and its arguments; `None` starts nothing.
    pub(crate) command: Option<Vec<String>>,
    /// `before_sleep`: the session is locked before the machine sleeps.
    pub(crate) before_sleep: bool,
    /// `after` (seconds, 0 to 86400): idle time until the session is locked; `None` (0)
    /// never.
    pub(crate) after: Option<Duration>,
}

impl Default for LockConfig {
    fn default() -> Self {
        Self {
            command: None,
            before_sleep: true,
            after: None,
        }
    }
}

/// `[lock]` as the file writes it.
#[derive(Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema), schemars(rename = "LockSettings"))]
#[serde(default, deny_unknown_fields)]
#[garde(allow_unvalidated)]
pub(super) struct Settings {
    /// The program that locks the session (an ext-session-lock-v1 client) and its arguments.
    pub(super) command: Option<Vec<String>>,
    /// Lock before the machine sleeps.
    before_sleep: bool,
    /// Seconds without input until the session is locked. Zero never locks it.
    #[garde(range(min = 0, max = 86400))]
    after: u64,
}

impl Default for Settings {
    fn default() -> Self {
        let d = LockConfig::default();
        Self {
            command: d.command,
            before_sleep: d.before_sleep,
            after: d.after.unwrap_or_default().as_secs(),
        }
    }
}

impl From<Settings> for LockConfig {
    fn from(settings: Settings) -> Self {
        Self {
            command: settings.command,
            before_sleep: settings.before_sleep,
            after: (settings.after != 0).then(|| Duration::from_secs(settings.after)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ConfigError, parse};
    use super::*;

    /// Without the section nothing is started: not at a sleep, not after an idle time.
    #[test]
    fn without_the_section_there_is_no_locker() {
        let lock = parse("").expect("the defaults").lock;
        assert_eq!(lock, LockConfig::default());
        assert_eq!((lock.command, lock.after), (None, None));
    }

    #[test]
    fn the_locker_and_its_times_are_read() {
        let lock = parse("[lock]\ncommand = [\"swaylock\", \"-f\"]")
            .expect("a locker")
            .lock;
        assert_eq!(
            lock,
            LockConfig {
                command: Some(vec!["swaylock".into(), "-f".into()]),
                before_sleep: true,
                after: None,
            }
        );
        let lock = parse("[lock]\nbefore_sleep = false\nafter = 300")
            .expect("without a command")
            .lock;
        assert!(!lock.before_sleep);
        assert_eq!(lock.after, Some(Duration::from_secs(300)));
        let never = parse("[lock]\nafter = 0").expect("never").lock;
        assert_eq!(never.after, None);
    }

    #[test]
    fn what_cannot_be_used_is_told_with_its_key() {
        for (text, path) in [
            ("lock = 3", "lock"),
            ("[lock]\ncommand = []", "lock.command"),
            ("[lock]\ncommand = \"swaylock\"", "lock.command"),
            ("[lock]\ncommand = [\"\"]", "lock.command"),
            ("[lock]\nbefore_sleep = 1", "lock.before_sleep"),
            ("[lock]\nafter = 86401", "lock.after"),
            ("[lock]\nafter = -1", "lock.after"),
            ("[lock]\ntimeout = 3", "lock.timeout"),
        ] {
            let Err(ConfigError::Invalid(problems)) = parse(text) else {
                panic!("{text:?} is refused with its problems");
            };
            let paths: Vec<&str> = problems.iter().map(|p| p.path.as_str()).collect();
            assert_eq!(paths, [path], "{text:?}");
        }
    }
}
