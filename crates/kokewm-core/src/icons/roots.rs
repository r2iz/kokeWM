// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashSet;
use std::env;
use std::ffi::OsString;
use std::path::PathBuf;

pub(super) struct IconRoots {
    pub(super) applications: Vec<PathBuf>,
    pub(super) themes: Vec<PathBuf>,
    pub(super) pixmaps: PathBuf,
}

impl IconRoots {
    pub(super) fn from_session_environment() -> Self {
        Self::from_environment(|key| env::var_os(key))
    }

    pub(super) fn from_environment(mut var: impl FnMut(&str) -> Option<OsString>) -> Self {
        let home = var("HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        let data_home = var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| home.as_ref().map(|home| home.join(".local/share")));
        let data_dirs = var("XDG_DATA_DIRS")
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let shares = unique_paths(
            data_home
                .into_iter()
                .chain(env::split_paths(&data_dirs).filter(|dir| dir.is_absolute()))
                .chain(
                    home.as_ref()
                        .map(|home| home.join(".local/share/flatpak/exports/share")),
                )
                .chain([PathBuf::from("/var/lib/flatpak/exports/share")]),
        );
        let applications = shares.iter().map(|dir| dir.join("applications")).collect();
        let themes = unique_paths(
            home.iter()
                .map(|home| home.join(".icons"))
                .chain(shares.iter().map(|dir| dir.join("icons"))),
        );
        Self {
            applications,
            themes,
            pixmaps: PathBuf::from("/usr/share/pixmaps"),
        }
    }
}

fn unique_paths(paths: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    paths.filter(|dir| seen.insert(dir.clone())).collect()
}
