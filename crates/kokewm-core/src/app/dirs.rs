// SPDX-License-Identifier: GPL-3.0-or-later
//! Where kokeWM keeps its files (m3-plan 3 の 34–40, 4.6): the one place that decides, once
//! at the start, the configuration, state and cache directories, the directories of an
//! installed kokeWM's data and libraries, and the runtime directory.

use std::ffi::OsString;
use std::path::PathBuf;

/// The directory of kokeWM's own, in each base directory of the environment.
const APP_DIR: &str = "kokewm";

/// Where an installed kokeWM finds its read-only files: its data (say `/usr/share/kokewm`,
/// the defaults it copies) and its libraries (say `/usr/lib/kokewm`, the policy host). The
/// binary builds them in; a cargo build has neither. `--data-dir` and `--lib-dir` override
/// them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstallLayout {
    pub(crate) data: Option<PathBuf>,
    pub(crate) lib: Option<PathBuf>,
}

impl InstallLayout {
    /// The layout of `data` and `lib`, each an absolute path or none (the binary checks its
    /// own when it is built; `--data-dir` and `--lib-dir` refuse any other).
    pub fn new(data: Option<PathBuf>, lib: Option<PathBuf>) -> Self {
        Self { data, lib }
    }
}

/// The directories of a session: as the command line gives them, and after
/// [`Dirs::resolve`] the ones the session uses (`None`: there is none).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Dirs {
    /// `--config-dir`: `config.toml` and `outputs.toml`.
    pub(crate) config: Option<PathBuf>,
    /// `--state-dir`: what kokeWM keeps of its own between sessions (from M3, the policy's
    /// markers and the record of the defaults it copied).
    pub(crate) state: Option<PathBuf>,
    /// `--cache-dir`: what kokeWM can make again (from M3, the compiled policy).
    pub(crate) cache: Option<PathBuf>,
    /// `XDG_RUNTIME_DIR`, where the sockets are; a display's files go in its
    /// `kokewm-<display>/`. No flag gives it.
    pub(crate) runtime: Option<PathBuf>,
    /// `--data-dir` and `--lib-dir` over the built-in layout.
    pub(crate) layout: InstallLayout,
}

impl Dirs {
    /// The directories of the session, from those the command line gives and the variables
    /// of the environment `env`, by the table of m3-plan 4.6:
    /// - config: `$XDG_CONFIG_HOME/kokewm`, else `$HOME/.config/kokewm`;
    /// - state: `$XDG_STATE_HOME/kokewm`, else `$HOME/.local/state/kokewm`;
    /// - cache: `$XDG_CACHE_HOME/kokewm`, else `$HOME/.cache/kokewm`;
    /// - runtime: `$XDG_RUNTIME_DIR`;
    /// - data and lib: as given (the environment has no say).
    ///
    /// With `--config-dir`, the state and the cache are only what the command line gives:
    /// a test or a session of its own writes nothing in the user's. A variable that is not
    /// an absolute path is not used (the XDG Base Directory specification).
    pub(crate) fn resolve(self, env: impl Fn(&str) -> Option<OsString>) -> Self {
        let absolute = |name: &str| env(name).map(PathBuf::from).filter(|p| p.is_absolute());
        // `$<name>/kokewm`, else `$HOME/<under_home>/kokewm`.
        let user_dir = |name: &str, under_home: &str| {
            absolute(name)
                .or_else(|| absolute("HOME").map(|home| home.join(under_home)))
                .map(|base| base.join(APP_DIR))
        };
        let config_given = self.config.is_some();
        let unless_config_given = |name: &str, under_home: &str| {
            if config_given {
                None
            } else {
                user_dir(name, under_home)
            }
        };
        Self {
            state: self
                .state
                .or_else(|| unless_config_given("XDG_STATE_HOME", ".local/state")),
            cache: self
                .cache
                .or_else(|| unless_config_given("XDG_CACHE_HOME", ".cache")),
            config: self
                .config
                .or_else(|| user_dir("XDG_CONFIG_HOME", ".config")),
            runtime: absolute("XDG_RUNTIME_DIR"),
            layout: self.layout,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::path::PathBuf;

    use super::{Dirs, InstallLayout};

    /// `dirs` resolved in an environment of `vars`.
    fn resolve(dirs: Dirs, vars: &[(&str, &str)]) -> Dirs {
        let vars: HashMap<&str, &str> = vars.iter().copied().collect();
        dirs.resolve(|name| vars.get(name).map(OsString::from))
    }

    fn some(path: &str) -> Option<PathBuf> {
        Some(PathBuf::from(path))
    }

    /// A user's environment with every base directory set.
    const XDG: [(&str, &str); 5] = [
        ("HOME", "/home/u"),
        ("XDG_CONFIG_HOME", "/x/config"),
        ("XDG_STATE_HOME", "/x/state"),
        ("XDG_CACHE_HOME", "/x/cache"),
        ("XDG_RUNTIME_DIR", "/run/user/1000"),
    ];

    /// The three rows of m3-plan 4.6: without arguments every directory is the
    /// environment's; with `--config-dir` alone the state and the cache are none (the tests
    /// and the sessions of their own write nothing in the user's); with all three, they are
    /// as given. The installed layout is as given either way.
    #[test]
    fn the_table_of_the_directories() {
        let layout = InstallLayout::new(some("/usr/share/kokewm"), some("/usr/lib/kokewm"));
        let rows = [
            (
                Dirs {
                    layout: layout.clone(),
                    ..Dirs::default()
                },
                Dirs {
                    config: some("/x/config/kokewm"),
                    state: some("/x/state/kokewm"),
                    cache: some("/x/cache/kokewm"),
                    runtime: some("/run/user/1000"),
                    layout: layout.clone(),
                },
            ),
            (
                Dirs {
                    config: some("/s/config"),
                    ..Dirs::default()
                },
                Dirs {
                    config: some("/s/config"),
                    runtime: some("/run/user/1000"),
                    ..Dirs::default()
                },
            ),
            (
                Dirs {
                    config: some("/s/config"),
                    state: some("/s/state"),
                    cache: some("/s/cache"),
                    layout: layout.clone(),
                    ..Dirs::default()
                },
                Dirs {
                    config: some("/s/config"),
                    state: some("/s/state"),
                    cache: some("/s/cache"),
                    runtime: some("/run/user/1000"),
                    layout,
                },
            ),
        ];
        for (given, expected) in rows {
            assert_eq!(resolve(given.clone(), &XDG), expected, "{given:?}");
        }
    }

    /// Without the XDG variables, the directories are under `$HOME`; a variable that is
    /// empty or relative is not used; without `$HOME` either, there is none.
    #[test]
    fn the_environment_falls_back_to_home_and_ignores_relative_values() {
        let home = Dirs {
            config: some("/home/u/.config/kokewm"),
            state: some("/home/u/.local/state/kokewm"),
            cache: some("/home/u/.cache/kokewm"),
            ..Dirs::default()
        };
        assert_eq!(resolve(Dirs::default(), &[("HOME", "/home/u")]), home);
        let unusable = [
            ("HOME", "/home/u"),
            ("XDG_CONFIG_HOME", ""),
            ("XDG_STATE_HOME", "state"),
            ("XDG_CACHE_HOME", "./cache"),
            ("XDG_RUNTIME_DIR", "run/user/1000"),
        ];
        assert_eq!(resolve(Dirs::default(), &unusable), home);
        for vars in [&[][..], &[("HOME", "")], &[("HOME", "home/u")]] {
            assert_eq!(resolve(Dirs::default(), vars), Dirs::default(), "{vars:?}");
        }
        assert_eq!(
            resolve(Dirs::default(), &[("XDG_CONFIG_HOME", "/x/config")]),
            Dirs {
                config: some("/x/config/kokewm"),
                ..Dirs::default()
            }
        );
    }

    /// A state or cache directory given without `--config-dir` is used as given, and the
    /// rest comes from the environment.
    #[test]
    fn a_state_or_cache_directory_alone_keeps_the_rest_of_the_environment() {
        let given = Dirs {
            state: some("/s/state"),
            ..Dirs::default()
        };
        assert_eq!(
            resolve(given, &XDG),
            Dirs {
                config: some("/x/config/kokewm"),
                state: some("/s/state"),
                cache: some("/x/cache/kokewm"),
                runtime: some("/run/user/1000"),
                layout: InstallLayout::default(),
            }
        );
    }
}
