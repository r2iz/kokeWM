// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::bitmap::{NamedIcon, load_named_icon};
use super::files::{ini_entries, read_ini};
use super::{IconBitmap, IconSize, valid_icon_name, valid_theme_name};

const FALLBACK: &str = "hicolor";

pub(super) struct ThemeLookup {
    roots: Vec<PathBuf>,
    themes: Vec<Theme>,
}

impl ThemeLookup {
    pub(super) fn load(roots: &[PathBuf], theme: Option<&str>) -> Self {
        let mut themes = Vec::new();
        let mut visited = HashSet::from([FALLBACK.to_owned()]);
        let mut remaining: Vec<_> = theme
            .filter(|name| valid_theme_name(name))
            .map(str::to_owned)
            .into_iter()
            .collect();
        while let Some(name) = remaining.pop() {
            if !visited.insert(name.clone()) {
                continue;
            }
            if let Some((theme, parents)) = Theme::load(roots, name) {
                themes.push(theme);
                remaining.extend(parents.into_iter().rev());
            }
        }
        if let Some((fallback, _)) = Theme::load(roots, FALLBACK.to_owned()) {
            themes.push(fallback);
        }
        Self {
            roots: roots.to_vec(),
            themes,
        }
    }

    pub(super) fn icon(&self, name: &str, size: IconSize) -> Option<IconBitmap> {
        if !valid_icon_name(name) {
            return None;
        }
        self.themes
            .iter()
            .find_map(|theme| theme.icon(&self.roots, name, size))
    }
}

struct Theme {
    name: String,
    directories: Vec<Directory>,
}

type Section<'a> = HashMap<&'a str, &'a str>;

impl Theme {
    fn load(roots: &[PathBuf], name: String) -> Option<(Self, Vec<String>)> {
        let (directories, parents) = roots.iter().find_map(|root| {
            let index = read_ini(&root.join(&name).join("index.theme"))?;
            Self::parse(&index)
        })?;
        Some((Self { name, directories }, parents))
    }

    fn parse(index: &str) -> Option<(Vec<Directory>, Vec<String>)> {
        let mut sections: HashMap<&str, Section<'_>> = HashMap::new();
        for (group, key, value) in ini_entries(index) {
            sections.entry(group).or_default().insert(key, value);
        }
        let header = sections.get("Icon Theme")?;
        let list = |key| {
            header
                .get(key)
                .into_iter()
                .flat_map(|value| value.split(',').map(str::trim))
        };
        let parents = list("Inherits")
            .filter(|name| valid_theme_name(name))
            .map(str::to_owned)
            .collect();
        let mut seen = HashSet::new();
        let directories = list("Directories")
            .chain(list("ScaledDirectories"))
            .filter(|path| seen.insert(*path))
            .filter_map(|path| Directory::parse(path, sections.get(path)?))
            .collect();
        Some((directories, parents))
    }

    fn icon(&self, roots: &[PathBuf], name: &str, size: IconSize) -> Option<IconBitmap> {
        let mut directories: Vec<_> = self
            .directories
            .iter()
            .enumerate()
            .map(|(index, dir)| (dir, dir.rank(size, index)))
            .collect();
        // A directory can only improve the result if its best possible format ranks higher.
        directories.sort_by_key(|(_, rank)| rank.png.min(rank.svg));

        let mut best = None;
        for (dir, rank) in directories {
            let earliest = rank.png.min(rank.svg);
            if best.as_ref().is_some_and(|(key, _)| *key <= earliest) {
                break;
            }
            let Some(icon) = roots.iter().find_map(|root| {
                load_named_icon(
                    &root.join(&self.name).join(&dir.path),
                    name,
                    size.physical(),
                )
            }) else {
                continue;
            };
            let key = match icon {
                NamedIcon::Png(_) => rank.png,
                NamedIcon::Svg(_) => rank.svg,
            };
            if best.as_ref().is_none_or(|(best_key, _)| key < *best_key) {
                best = Some((key, icon.into_bitmap()));
            }
        }
        best.map(|(_, bitmap)| bitmap)
    }
}

struct Directory {
    path: PathBuf,
    min: u32,
    max: u32,
    scale: u32,
    scalable: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DirectoryRank {
    Exact,
    Scalable,
    Nearby(u32),
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum FormatPriority {
    Png,
    Svg,
}

type CandidateRank = (DirectoryRank, FormatPriority, usize);

struct DirectoryRanks {
    png: CandidateRank,
    svg: CandidateRank,
}

impl Directory {
    fn parse(path: &str, section: &Section<'_>) -> Option<Self> {
        if !path.split('/').all(valid_theme_name) {
            return None;
        }
        let size: u32 = section.get("Size")?.parse().ok()?;
        let scale = number(section, "Scale", 1)?;
        if size == 0 || scale == 0 {
            return None;
        }
        let kind = section.get("Type").copied().unwrap_or("Threshold");
        let (min, max) = match kind {
            "Fixed" => (size, size),
            "Scalable" => (
                number(section, "MinSize", size)?,
                number(section, "MaxSize", size)?,
            ),
            "Threshold" => {
                let threshold = number(section, "Threshold", 2)?;
                (
                    size.saturating_sub(threshold),
                    size.saturating_add(threshold),
                )
            }
            _ => return None,
        };
        (min <= max).then(|| Self {
            path: Path::new(path).to_owned(),
            min,
            max,
            scale,
            scalable: kind == "Scalable",
        })
    }

    fn rank(&self, size: IconSize, index: usize) -> DirectoryRanks {
        let range = self.min..=self.max;
        let matches_logical = range.contains(&size.logical);
        let matches_scale_and_size =
            self.scale.saturating_mul(120) == size.scale120 && matches_logical;
        if !self.scalable && matches_scale_and_size {
            return DirectoryRanks {
                png: (DirectoryRank::Exact, FormatPriority::Png, index),
                svg: (DirectoryRank::Exact, FormatPriority::Svg, index),
            };
        }
        let min = self.min.saturating_mul(self.scale);
        let max = self.max.saturating_mul(self.scale);
        let nearby = DirectoryRank::Nearby(size.physical.abs_diff(size.physical.clamp(min, max)));
        let svg = if self.scalable && (matches_logical || (min..=max).contains(&size.physical)) {
            DirectoryRank::Scalable
        } else {
            nearby
        };
        let png = if self.scalable && matches_scale_and_size {
            DirectoryRank::Scalable
        } else {
            nearby
        };
        DirectoryRanks {
            png: (png, FormatPriority::Png, index),
            svg: (svg, FormatPriority::Svg, index),
        }
    }
}

fn number(section: &Section<'_>, key: &str, default: u32) -> Option<u32> {
    section
        .get(key)
        .map_or(Some(default), |value| value.parse().ok())
}
