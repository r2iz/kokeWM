// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the fonts come from, which names the generic families map to, and the fallback
//! chain (ADR-031 decision 20; m6-plan 3 の 37). Loading is the worker's: a system's fonts
//! take tens of ms (M6 P0: 41–99 ms), never the main loop's.

use std::path::PathBuf;

use cosmic_text::{Fallback, FontSystem, PlatformFallback, fontdb};
use unicode_script::Script;

/// Which fonts a [`Typesetter`](crate::Typesetter) or a [`TextWorker`](crate::TextWorker)
/// loads, the names of the generic families, and the locale the fallback chain sees.
#[derive(Clone, Debug)]
pub struct FontLibrary {
    sources: Sources,
    families: Families,
    locale: String,
    #[cfg(test)]
    pub(crate) stock_chain: bool,
    #[cfg(test)]
    pub(crate) gate: Option<std::sync::Arc<crate::worker::tests::Gate>>,
    /// Holds the worker before each shape until it is opened.
    #[cfg(test)]
    pub(crate) shape_gate: Option<std::sync::Arc<crate::worker::tests::Gate>>,
}

#[derive(Clone, Debug)]
enum Sources {
    /// The directories of the system's fontconfig configuration.
    System,
    /// These directories only (tests read the bundled fonts alone: m6-plan 6.5).
    Dirs(Vec<PathBuf>),
}

/// The names the generic families map to (`[ui] font_sans` and its kin).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Families {
    /// `sans-serif`.
    pub sans_serif: String,
    /// `serif`.
    pub serif: String,
    /// `monospace`.
    pub monospace: String,
}

impl Default for Families {
    fn default() -> Self {
        Self {
            sans_serif: "Noto Sans".to_owned(),
            serif: "Noto Serif".to_owned(),
            monospace: "Noto Sans Mono".to_owned(),
        }
    }
}

/// The generation of the loaded fonts: it advances each time they are loaded, so that a
/// shape of older fonts is never taken for one of the current ones (ADR-031 decision 19).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontEpoch(u64);

impl FontEpoch {
    /// Before any font is loaded.
    pub const NONE: Self = Self(0);

    pub(crate) fn next(self) -> Self {
        Self(self.0 + 1)
    }

    /// The epoch as a number (for the ledger and logs).
    pub fn get(self) -> u64 {
        self.0
    }
}

impl FontLibrary {
    /// The fonts of the system's fontconfig directories, with the default families, for
    /// `locale` (such as `ja_JP.UTF-8` or `ja-JP`).
    pub fn system(locale: &str) -> Self {
        Self::new(Sources::System, locale)
    }

    /// The fonts of `dirs` only, in directory order then file path order, for `locale`.
    pub fn from_dirs(dirs: impl IntoIterator<Item = PathBuf>, locale: &str) -> Self {
        Self::new(Sources::Dirs(dirs.into_iter().collect()), locale)
    }

    fn new(sources: Sources, locale: &str) -> Self {
        Self {
            sources,
            families: Families::default(),
            locale: bcp47(locale),
            #[cfg(test)]
            stock_chain: false,
            #[cfg(test)]
            gate: None,
            #[cfg(test)]
            shape_gate: None,
        }
    }

    /// The same library with the generic families mapped to `families`.
    pub fn with_families(mut self, families: Families) -> Self {
        self.families = families;
        self
    }

    /// The locale the fallback chain sees, as a BCP 47 tag (`ja-JP`).
    pub fn locale(&self) -> &str {
        &self.locale
    }

    /// The families.
    pub fn families(&self) -> &Families {
        &self.families
    }

    /// Loads the fonts into a font system: slow (it reads every font's tables), so only on
    /// a thread that is not the main loop's.
    pub(crate) fn load(&self) -> FontSystem {
        #[cfg(test)]
        if let Some(gate) = &self.gate {
            gate.pass();
        }
        let mut db = fontdb::Database::new();
        match &self.sources {
            Sources::System => db.load_system_fonts(),
            Sources::Dirs(dirs) => {
                for dir in dirs {
                    // Equally close fallback faces are tried in registration order.
                    let mut scanned = fontdb::Database::new();
                    scanned.load_fonts_dir(dir);
                    let mut faces: Vec<_> = scanned.faces().collect();
                    faces.sort_by_key(|&face| {
                        let path = match &face.source {
                            fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => {
                                Some(path)
                            }
                            fontdb::Source::Binary(_) => None,
                        };
                        (path, face.index)
                    });
                    for face in faces {
                        db.push_face_info(face.clone());
                    }
                }
            }
        }
        db.set_sans_serif_family(self.families.sans_serif.clone());
        db.set_serif_family(self.families.serif.clone());
        db.set_monospace_family(self.families.monospace.clone());
        self.font_system(self.locale.clone(), db)
    }

    /// A font system over `db` (loaded already) with the library's fallback chain.
    pub(crate) fn font_system(&self, locale: String, db: fontdb::Database) -> FontSystem {
        #[cfg(test)]
        if self.stock_chain {
            return FontSystem::new_with_locale_and_db_and_fallback(locale, db, PlatformFallback);
        }
        FontSystem::new_with_locale_and_db_and_fallback(locale, db, KokeFallback)
    }
}

/// A font system of no fonts (a placeholder while one is rebuilt).
pub(crate) fn empty_system() -> FontSystem {
    FontSystem::new_with_locale_and_db_and_fallback(
        String::new(),
        fontdb::Database::new(),
        PlatformFallback,
    )
}

/// `ja_JP.UTF-8@x` as `ja-JP`: a POSIX locale's language and territory as a BCP 47 tag.
fn bcp47(locale: &str) -> String {
    let base = locale.split(['.', '@']).next().unwrap_or("");
    let tag = base.replace('_', "-");
    if tag.is_empty() || tag == "C" || tag == "POSIX" {
        "en-US".to_owned()
    } else {
        tag
    }
}

/// cosmic-text's Unix chain, with Han and Bopomofo chosen by the locale's language subtag:
/// the stock chain compares the whole locale with `ja`, so `ja-JP` got Noto Sans CJK SC (the
/// M4 text spike's finding, again on 0.19.0 in M6 P0).
struct KokeFallback;

impl Fallback for KokeFallback {
    fn common_fallback(&self) -> &[&'static str] {
        PlatformFallback.common_fallback()
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        PlatformFallback.forbidden_fallback()
    }

    fn script_fallback(&self, script: Script, locale: &str) -> &[&'static str] {
        if !matches!(script, Script::Han | Script::Bopomofo) {
            return PlatformFallback.script_fallback(script, locale);
        }
        let locale = locale.to_ascii_lowercase();
        let mut subtags = locale.split(['-', '_']);
        let language = subtags.next().unwrap_or("");
        let rest: Vec<&str> = subtags.collect();
        match language {
            "ja" => &["Noto Sans CJK JP"],
            "ko" => &["Noto Sans CJK KR"],
            "zh" if rest.contains(&"hk") || rest.contains(&"mo") => &["Noto Sans CJK HK"],
            "zh" if rest.contains(&"tw") || rest.contains(&"hant") => &["Noto Sans CJK TC"],
            _ => &["Noto Sans CJK SC"],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_fonts_break_fallback_ties_in_file_order() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fonts");
        let fonts = FontLibrary::from_dirs([dir], "ja-JP").load();
        let faces: Vec<_> = fonts
            .db()
            .faces()
            .filter(|face| face.post_script_name.starts_with("NotoSansCJK"))
            .map(|face| face.post_script_name.as_str())
            .collect();
        assert_eq!(faces, ["NotoSansCJKjp-Regular", "NotoSansCJKsc-Regular"]);
    }

    #[test]
    fn posix_locales_become_bcp47_tags() {
        for (posix, tag) in [
            ("ja_JP.UTF-8", "ja-JP"),
            ("ja-JP", "ja-JP"),
            ("zh_TW.UTF-8@x", "zh-TW"),
            ("C", "en-US"),
            ("POSIX", "en-US"),
            ("", "en-US"),
        ] {
            assert_eq!(bcp47(posix), tag, "{posix}");
        }
    }

    #[test]
    fn han_follows_the_language_subtag() {
        for (locale, family) in [
            ("ja-JP", "Noto Sans CJK JP"),
            ("ja", "Noto Sans CJK JP"),
            ("ko-KR", "Noto Sans CJK KR"),
            ("zh-TW", "Noto Sans CJK TC"),
            ("zh-Hant-TW", "Noto Sans CJK TC"),
            ("zh-HK", "Noto Sans CJK HK"),
            ("zh-CN", "Noto Sans CJK SC"),
            ("en-US", "Noto Sans CJK SC"),
        ] {
            assert_eq!(
                KokeFallback.script_fallback(Script::Han, locale),
                [family],
                "{locale}"
            );
        }
        assert_eq!(
            KokeFallback.script_fallback(Script::Latin, "ja-JP"),
            PlatformFallback.script_fallback(Script::Latin, "ja-JP")
        );
    }
}
