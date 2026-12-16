// SPDX-License-Identifier: GPL-3.0-or-later
//! What the trial directory's files say (ADR-027 decision 13), read and written as text:
//! a trial marker (`trial/<effect>`) and the records of proven and quarantined effects, on two
//! shelves ([`Shelf`]): the built-ins' (`trial/proven`, `trial/quarantined`), which the builds
//! before M7 read and rewrite whole too, and the user shaders' (`trial/users-proven`,
//! `trial/users-quarantined`), which no earlier build opens (CXR5-1: m3 drops the lines of
//! names it does not know). Pure.
//!
//! A marker:
//!
//! ```text
//! kokewm trial marker 1
//! build=<build>
//! effect=<effect>
//! generation=<n>
//! pid=<pid>
//! started=<CLOCK_MONOTONIC nanoseconds>
//! ```
//!
//! A record file is its header (`kokewm trial proven 1`, `kokewm trial quarantined 1`), then
//! one `<effect> <build>` line per entry, the oldest first. An effect is a built-in's name or a
//! user shader's (`user-<64 lowercase hex>`, M7: `super::TrialKey`).

use std::fmt::Write as _;

/// The first line of a marker.
const MARKER_HEADER: &str = "kokewm trial marker 1";
/// The most entries a record file keeps: the newest (a build's effects take a line each,
/// and every build of a development tree is a build of its own).
pub(super) const MAX_ENTRIES: usize = 1024;
/// The longest build ID.
const MAX_BUILD: usize = 128;
/// The longest effect name of a built-in.
const MAX_EFFECT: usize = 32;
/// The prefix of a user shader's name, and the hex digits of its key after it.
const USER: &str = "user-";
const USER_HEX: usize = 64;

/// Whether `name` can name an effect: 1 to 32 of `a`–`z`, `0`–`9` and `-`, or a user
/// shader's `user-` and 64 lowercase hex digits (a file name in the trial directory, never a
/// record file's or a temporary file's).
pub(super) fn is_effect_name(name: &str) -> bool {
    if let Some(hex) = name.strip_prefix(USER) {
        return hex.len() == USER_HEX
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    }
    (1..=MAX_EFFECT).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether `id` can be a build ID: 1 to 128 printable ASCII characters, no space.
pub(super) fn is_build_id(id: &str) -> bool {
    (1..=MAX_BUILD).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_graphic())
}

/// A trial marker's content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Marker {
    pub(super) build: String,
    pub(super) effect: String,
    /// Which trial of this process it was (for the log).
    pub(super) generation: u64,
    pub(super) pid: u32,
    /// When it began, in CLOCK_MONOTONIC nanoseconds (for the log).
    pub(super) started: u64,
}

/// A marker that cannot be read as one.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a trial marker: {0}")]
pub(super) struct Corrupt(&'static str);

impl Marker {
    /// The marker as its file holds it.
    pub(super) fn to_text(&self) -> String {
        format!(
            "{MARKER_HEADER}\nbuild={}\neffect={}\ngeneration={}\npid={}\nstarted={}\n",
            self.build, self.effect, self.generation, self.pid, self.started
        )
    }

    /// The marker of `bytes`: the header, then each field once, in this order.
    pub(super) fn parse(bytes: &[u8]) -> Result<Self, Corrupt> {
        let text = std::str::from_utf8(bytes).map_err(|_| Corrupt("not UTF-8"))?;
        let mut lines = text.lines();
        if lines.next() != Some(MARKER_HEADER) {
            return Err(Corrupt("no header"));
        }
        let mut field = |name: &'static str| {
            lines
                .next()
                .and_then(|line| line.strip_prefix(name)?.strip_prefix('='))
                .ok_or(Corrupt(name))
        };
        let build = field("build")?.to_owned();
        let effect = field("effect")?.to_owned();
        let number = |text: &str, name| text.parse::<u64>().map_err(|_| Corrupt(name));
        let generation = number(field("generation")?, "generation")?;
        let pid = field("pid")?.parse::<u32>().map_err(|_| Corrupt("pid"))?;
        let started = number(field("started")?, "started")?;
        if lines.next().is_some() {
            return Err(Corrupt("more lines"));
        }
        if !is_build_id(&build) {
            return Err(Corrupt("build"));
        }
        if !is_effect_name(&effect) {
            return Err(Corrupt("effect"));
        }
        Ok(Self {
            build,
            effect,
            generation,
            pid,
            started,
        })
    }
}

/// Which record file.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum RecordKind {
    Proven,
    Quarantined,
}

/// Whose record files: the built-in effects', or the user shaders' (the module
/// documentation).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Shelf {
    Users,
    Builtins,
}

impl Shelf {
    /// Both, the users' first: a move of lines from the built-ins' files writes the users'
    /// before it leaves them out of the built-ins' (a crash between leaves them in both).
    pub(super) const ALL: [Self; 2] = [Self::Users, Self::Builtins];

    /// The shelf of effect `name`'s records.
    pub(super) fn of(name: &str) -> Self {
        if name.starts_with(USER) {
            Self::Users
        } else {
            Self::Builtins
        }
    }
}

impl RecordKind {
    /// Both.
    pub(super) const ALL: [Self; 2] = [Self::Proven, Self::Quarantined];

    /// Its file's name on `shelf` in the trial directory.
    pub(super) fn file(self, shelf: Shelf) -> &'static str {
        match (self, shelf) {
            (Self::Proven, Shelf::Builtins) => "proven",
            (Self::Quarantined, Shelf::Builtins) => "quarantined",
            (Self::Proven, Shelf::Users) => "users-proven",
            (Self::Quarantined, Shelf::Users) => "users-quarantined",
        }
    }

    fn header(self) -> &'static str {
        match self {
            Self::Proven => "kokewm trial proven 1",
            Self::Quarantined => "kokewm trial quarantined 1",
        }
    }
}

/// One entry: an effect of a build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) effect: String,
    pub(super) build: String,
}

/// The entries of a record file, the oldest first, each once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Records {
    entries: Vec<Entry>,
}

/// What reading a record file found wrong, besides what it kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Damage {
    /// Not this kind's file: nothing of it is used.
    Header,
    /// This many lines were no entry, and are dropped.
    Lines(usize),
}

impl Records {
    /// The entries of `bytes`, a `kind` file, and what was wrong with it. A file of another
    /// header is read as empty; a line that is no entry is dropped.
    pub(super) fn parse(kind: RecordKind, bytes: &[u8]) -> (Self, Option<Damage>) {
        let text = String::from_utf8_lossy(bytes);
        let mut lines = text.lines();
        if lines.next() != Some(kind.header()) {
            return (Self::default(), Some(Damage::Header));
        }
        let mut records = Self::default();
        let mut bad = 0;
        for line in lines {
            match line.split_once(' ') {
                Some((effect, build)) if is_effect_name(effect) && is_build_id(build) => {
                    records.insert(effect, build);
                }
                _ => bad += 1,
            }
        }
        (records, (bad > 0).then_some(Damage::Lines(bad)))
    }

    /// The file's text.
    pub(super) fn to_text(&self, kind: RecordKind) -> String {
        let mut text = format!("{}\n", kind.header());
        for entry in &self.entries {
            let _ = writeln!(text, "{} {}", entry.effect, entry.build);
        }
        text
    }

    /// Whether it holds `effect` of `build`.
    pub(super) fn contains(&self, effect: &str, build: &str) -> bool {
        self.entries
            .iter()
            .any(|e| e.effect == effect && e.build == build)
    }

    /// Adds `effect` of `build` as the newest entry (moving it there if held), keeping the
    /// newest [`MAX_ENTRIES`].
    pub(super) fn insert(&mut self, effect: &str, build: &str) {
        self.entries
            .retain(|e| !(e.effect == effect && e.build == build));
        self.entries.push(Entry {
            effect: effect.into(),
            build: build.into(),
        });
        let excess = self.entries.len().saturating_sub(MAX_ENTRIES);
        self.entries.drain(..excess);
    }

    /// The effects of `build`'s entries, the oldest first.
    pub(super) fn of_build<'a>(&'a self, build: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.entries
            .iter()
            .filter(move |e| e.build == build)
            .map(|e| e.effect.as_str())
    }

    /// Removes the entries of `build` whose effect `matches`; returns their effects.
    pub(super) fn remove(&mut self, build: &str, matches: impl Fn(&str) -> bool) -> Vec<String> {
        let mut removed = Vec::new();
        self.entries.retain(|e| {
            let gone = e.build == build && matches(&e.effect);
            if gone {
                removed.push(e.effect.clone());
            }
            !gone
        });
        removed
    }

    /// Takes out the entries whose effect is not on `shelf`, the oldest first.
    fn take_off(&mut self, shelf: Shelf) -> Vec<Entry> {
        let (kept, off) = std::mem::take(&mut self.entries)
            .into_iter()
            .partition(|e| Shelf::of(&e.effect) == shelf);
        self.entries = kept;
        off
    }
}

/// The records of a kind on both shelves, each entry on its effect's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Shelved {
    users: Records,
    builtins: Records,
}

impl Shelved {
    /// The records of the two files of a kind, read; an entry in the other shelf's file (a
    /// user shader's in the built-ins', which an earlier M7 build wrote) is moved to its own.
    /// Whether any was (the files are to be written again).
    pub(super) fn of_files(mut builtins: Records, mut users: Records) -> (Self, bool) {
        let to_users = builtins.take_off(Shelf::Builtins);
        let to_builtins = users.take_off(Shelf::Users);
        let moved = !to_users.is_empty() || !to_builtins.is_empty();
        for entry in to_users {
            users.insert(&entry.effect, &entry.build);
        }
        for entry in to_builtins {
            builtins.insert(&entry.effect, &entry.build);
        }
        (Self { users, builtins }, moved)
    }

    /// The records on `shelf`.
    pub(super) fn on(&self, shelf: Shelf) -> &Records {
        match shelf {
            Shelf::Users => &self.users,
            Shelf::Builtins => &self.builtins,
        }
    }

    fn on_mut(&mut self, shelf: Shelf) -> &mut Records {
        match shelf {
            Shelf::Users => &mut self.users,
            Shelf::Builtins => &mut self.builtins,
        }
    }

    /// Whether it holds `effect` of `build`.
    pub(super) fn contains(&self, effect: &str, build: &str) -> bool {
        self.on(Shelf::of(effect)).contains(effect, build)
    }

    /// Adds `effect` of `build` as its shelf's newest entry ([`Records::insert`]).
    pub(super) fn insert(&mut self, effect: &str, build: &str) {
        self.on_mut(Shelf::of(effect)).insert(effect, build);
    }

    /// The effects of `build`'s entries: the users', then the built-ins', each the oldest
    /// first.
    pub(super) fn of_build<'a>(&'a self, build: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.users
            .of_build(build)
            .chain(self.builtins.of_build(build))
    }

    /// Removes the entries of `build` whose effect `matches` from both shelves; returns their
    /// effects.
    pub(super) fn remove(&mut self, build: &str, matches: impl Fn(&str) -> bool) -> Vec<String> {
        let mut removed = self.users.remove(build, &matches);
        removed.extend(self.builtins.remove(build, &matches));
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Corrupt, Damage, MAX_ENTRIES, Marker, RecordKind, Records, is_build_id, is_effect_name,
    };

    fn marker() -> Marker {
        Marker {
            build: "a1b2c3d4e5f6-000000000000-111111111111".into(),
            effect: "zap".into(),
            generation: 3,
            pid: 4242,
            started: 1_791_000_000,
        }
    }

    #[test]
    fn a_marker_reads_back_as_written() {
        let m = marker();
        let text = m.to_text();
        assert_eq!(
            text,
            "kokewm trial marker 1\nbuild=a1b2c3d4e5f6-000000000000-111111111111\neffect=zap\n\
             generation=3\npid=4242\nstarted=1791000000\n"
        );
        assert_eq!(Marker::parse(text.as_bytes()), Ok(m));
    }

    /// Anything but the exact shape is corrupt: a torn write, another file, a field out of
    /// place, a name that is no effect's.
    #[test]
    fn a_marker_of_another_shape_is_corrupt() {
        let good = marker().to_text();
        let cut = &good[..good.len() / 2];
        let swapped = good.replace("build=", "effect=x\nbuild=");
        let spaced = good.replace("build=a1", "build=a 1");
        let upper = good.replace("effect=zap", "effect=Zap");
        let extra = format!("{good}more\n");
        for bad in [
            "",
            cut,
            "kokewm trial proven 1\n",
            &swapped,
            &spaced,
            &upper,
            &extra,
        ] {
            assert!(Marker::parse(bad.as_bytes()).is_err(), "{bad:?}");
        }
        assert_eq!(Marker::parse(&[0xff, 0xfe]), Err(Corrupt("not UTF-8")));
    }

    #[test]
    fn names_and_build_ids() {
        let user = format!("user-{}", "0a".repeat(32));
        for name in ["zap", "expo", "screen-zoom", "a1", &user] {
            assert!(is_effect_name(name), "{name}");
        }
        let upper = format!("user-{}", "0A".repeat(32));
        let short = format!("user-{}", "0a".repeat(31));
        for name in [
            "",
            "Zap",
            "zap.tmp",
            ".zap",
            "z p",
            &"x".repeat(33),
            &upper,
            &short,
        ] {
            assert!(!is_effect_name(name), "{name}");
        }
        for id in ["unknown", "exe-1-2-3-4.5", &"x".repeat(128)] {
            assert!(is_build_id(id), "{id}");
        }
        for id in ["", "a b", "a\tb", "ü", &"x".repeat(129)] {
            assert!(!is_build_id(id), "{id}");
        }
    }

    #[test]
    fn records_read_back_as_written() {
        let mut r = Records::default();
        r.insert("zap", "b1");
        r.insert("expo", "b1");
        r.insert("zap", "b2");
        let text = r.to_text(RecordKind::Proven);
        assert_eq!(text, "kokewm trial proven 1\nzap b1\nexpo b1\nzap b2\n");
        assert_eq!(
            Records::parse(RecordKind::Proven, text.as_bytes()),
            (r, None)
        );
    }

    /// A file of another kind is not used; lines that are no entry are dropped and counted.
    #[test]
    fn damaged_records_keep_what_they_can() {
        let (r, damage) =
            Records::parse(RecordKind::Quarantined, b"kokewm trial proven 1\nzap b1\n");
        assert_eq!((r, damage), (Records::default(), Some(Damage::Header)));
        let (r, damage) = Records::parse(
            RecordKind::Quarantined,
            b"kokewm trial quarantined 1\nzap b1\nnonsense\nZAP b1\nexpo b 2\n\ncube b3\n",
        );
        assert!(r.contains("zap", "b1") && r.contains("cube", "b3"));
        assert!(!r.contains("expo", "b"));
        assert_eq!(damage, Some(Damage::Lines(4)));
    }

    /// The newest entries are kept; an entry added again becomes the newest.
    #[test]
    fn records_keep_the_newest_entries() {
        let mut r = Records::default();
        r.insert("zap", "b0");
        for i in 1..=MAX_ENTRIES {
            r.insert("expo", &format!("b{i}"));
        }
        assert!(!r.contains("zap", "b0"));
        assert!(r.contains("expo", "b1"));
        r.insert("expo", "b1");
        r.insert("cube", "new");
        assert!(r.contains("expo", "b1") && !r.contains("expo", "b2"));
    }

    #[test]
    fn removing_takes_one_builds_matching_effects() {
        let mut r = Records::default();
        r.insert("zap", "b1");
        r.insert("expo", "b1");
        r.insert("zap", "b2");
        assert_eq!(r.remove("b1", |e| e == "zap"), ["zap"]);
        assert!(r.contains("zap", "b2") && r.contains("expo", "b1"));
        assert_eq!(r.remove("b1", |_| true), ["expo"]);
        assert!(r.contains("zap", "b2"));
    }
}
