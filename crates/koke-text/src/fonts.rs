// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the fonts come from, which names the generic families map to, and the fallback
//! chain (ADR-031 decision 20; m6-plan 3 の 37). Loading is the worker's: a system's fonts
//! take tens of ms (M6 P0: 41–99 ms), never the main loop's.

use std::cmp::Reverse;
use std::path::PathBuf;
use std::sync::Arc;

use cosmic_text::{Fallback, FontSystem, PlatformFallback, fontdb};
use unicode_script::Script;

use crate::faces::MatchedFaces;
use crate::matching::FontMatcher;
use crate::style::FontFamily;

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
    /// Stands for the system's font directories.
    #[cfg(test)]
    system_dir: Option<PathBuf>,
}

#[derive(Clone, Debug)]
enum Sources {
    /// The faces the matcher names.
    Matched(Arc<dyn FontMatcher>),
    /// The directories of the system's fontconfig configuration.
    System,
    /// These directories only (tests read the bundled fonts alone: m6-plan 6.5).
    Dirs(Vec<PathBuf>),
}

/// The names the generic families map to (`[ui] font_sans` and its kin). None is the
/// [`FontMatcher`]'s choice, or without a matcher Noto's family.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Families {
    /// `sans-serif`.
    pub sans_serif: Option<String>,
    /// `serif`.
    pub serif: Option<String>,
    /// `monospace`.
    pub monospace: Option<String>,
}

impl Families {
    /// The families to ask a [`FontMatcher`] for when a text is to be in `family`.
    pub(crate) fn asked_for(&self, family: &FontFamily) -> Vec<String> {
        let (configured, generic) = match family {
            FontFamily::SansSerif => (&self.sans_serif, "sans-serif"),
            FontFamily::Serif => (&self.serif, "serif"),
            FontFamily::Monospace => (&self.monospace, "monospace"),
            FontFamily::Named(name) => return vec![name.clone()],
        };
        (configured.iter().cloned())
            .chain([generic.to_owned()])
            .collect()
    }
}

/// What a library's fonts are loaded into.
pub(crate) struct LoadedFonts {
    pub(crate) system: FontSystem,
    /// The matcher's faces; none when cosmic-text chooses among the font system's.
    pub(crate) matched: Option<MatchedFaces>,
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
    /// The faces `matcher` names, in its order, for `locale` (such as `ja_JP.UTF-8` or
    /// `ja-JP`). When it names none as the fonts load, they are [`Self::system`]'s.
    pub fn matched(matcher: Arc<dyn FontMatcher>, locale: &str) -> Self {
        Self::new(Sources::Matched(matcher), locale)
    }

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
            #[cfg(test)]
            system_dir: None,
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

    /// Loads the fonts into a font system: slow (it asks the matcher, or reads every font's
    /// tables), so only on a thread that is not the main loop's.
    pub(crate) fn load(&self) -> LoadedFonts {
        #[cfg(test)]
        if let Some(gate) = &self.gate {
            gate.pass();
        }
        if let Sources::Matched(matcher) = &self.sources {
            let (matcher, families) = (matcher.clone(), self.families.clone());
            match MatchedFaces::load(matcher, families, self.locale.clone()) {
                Ok((system, matched)) => {
                    return LoadedFonts {
                        system,
                        matched: Some(matched),
                    };
                }
                Err(error) => {
                    tracing::warn!(%error, "the fonts could not be matched: the built-in table chooses among the system's");
                }
            }
        }
        let mut db = fontdb::Database::new();
        match &self.sources {
            Sources::System | Sources::Matched(_) => {
                self.load_system(&mut db);
                stand_in_weights(&mut db, self.generic_families().iter().chain(CJK_FAMILIES));
            }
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
        let [sans_serif, serif, monospace] = self.generic_families();
        db.set_sans_serif_family(sans_serif);
        db.set_serif_family(serif);
        db.set_monospace_family(monospace);
        LoadedFonts {
            system: self.font_system(self.locale.clone(), db),
            matched: None,
        }
    }

    /// `sans-serif`, `serif` and `monospace` without a matcher.
    fn generic_families(&self) -> [&str; 3] {
        let Families {
            sans_serif,
            serif,
            monospace,
        } = &self.families;
        [
            sans_serif.as_deref().unwrap_or("Noto Sans"),
            serif.as_deref().unwrap_or("Noto Serif"),
            monospace.as_deref().unwrap_or("Noto Sans Mono"),
        ]
    }

    fn load_system(&self, db: &mut fontdb::Database) {
        #[cfg(test)]
        if let Some(dir) = &self.system_dir {
            return db.load_fonts_dir(dir);
        }
        db.load_system_fonts();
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
        match cjk_region(locale) {
            Some("JP") => &["Noto Sans CJK JP"],
            Some("KR") => &["Noto Sans CJK KR"],
            Some("HK") => &["Noto Sans CJK HK"],
            Some("TC") => &["Noto Sans CJK TC"],
            _ => &["Noto Sans CJK SC"],
        }
    }
}

/// The families the fallback chain sets Han, kana and Hangul in.
const CJK_FAMILIES: &[&str] = &[
    "Noto Sans CJK JP",
    "Noto Sans CJK KR",
    "Noto Sans CJK HK",
    "Noto Sans CJK TC",
    "Noto Sans CJK SC",
];

/// Gives each of `families` a face of every hundredth weight it has none of: its nearest
/// face (the heavier of two) under that weight. cosmic-text passes over a family without the
/// weight asked for, and ends in the first face of any family, of whatever design.
fn stand_in_weights<'a>(
    db: &mut fontdb::Database,
    families: impl IntoIterator<Item = &'a &'a str>,
) {
    for family in families {
        let faces: Vec<fontdb::FaceInfo> = (db.faces())
            .filter(|face| face.families.iter().any(|(name, _)| name == family))
            .filter(|face| (face.style, face.stretch) == Default::default())
            .cloned()
            .collect();
        for weight in (100..=900).step_by(100) {
            let nearest = (faces.iter())
                .min_by_key(|face| (face.weight.0.abs_diff(weight), Reverse(face.weight.0)));
            if let Some(face) = nearest
                && face.weight.0 != weight
            {
                db.push_face_info(fontdb::FaceInfo {
                    weight: fontdb::Weight(weight),
                    ..face.clone()
                });
            }
        }
    }
}

/// The region of Noto's CJK families whose forms a language (a BCP 47 tag) is written in;
/// none for a language not written in Han.
pub(crate) fn cjk_region(language: &str) -> Option<&'static str> {
    let language = language.to_ascii_lowercase();
    let mut subtags = language.split(['-', '_']);
    let primary = subtags.next().unwrap_or("");
    let rest: Vec<&str> = subtags.collect();
    match primary {
        "ja" => Some("JP"),
        "ko" => Some("KR"),
        "zh" if rest.contains(&"hk") || rest.contains(&"mo") => Some("HK"),
        "zh" if rest.contains(&"tw") || rest.contains(&"hant") => Some("TC"),
        "zh" => Some("SC"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matching::{FontFace, FontQuery, MatchError};
    use crate::{Overflow, TextStyle, Typesetter, TypesetterLimits};

    #[test]
    fn explicit_fonts_break_fallback_ties_in_file_order() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fonts");
        let fonts = FontLibrary::from_dirs([dir], "ja-JP").load().system;
        let faces: Vec<_> = fonts
            .db()
            .faces()
            .filter(|face| face.post_script_name.starts_with("NotoSansCJK"))
            .map(|face| face.post_script_name.as_str())
            .collect();
        assert_eq!(faces, ["NotoSansCJKjp-Regular", "NotoSansCJKsc-Regular"]);
    }

    #[derive(Debug)]
    struct NoFontconfig;

    impl FontMatcher for NoFontconfig {
        fn faces(&self, _query: &FontQuery) -> Result<Vec<FontFace>, MatchError> {
            Err(MatchError::new("not installed"))
        }
    }

    /// The faces that set `text` at `weight` from `library`'s fonts.
    fn faces_of(library: &FontLibrary, text: &str, weight: u16) -> Vec<String> {
        let mut typesetter = Typesetter::load(library, TypesetterLimits::default());
        let style = TextStyle::new(FontFamily::SansSerif, 20.0, weight, Overflow::Clip);
        let shape = typesetter.shape(text, &style, f32::INFINITY);
        let spans = typesetter
            .face_spans(shape.id)
            .expect("the shape is cached");
        spans.into_iter().map(|span| span.face).collect()
    }

    /// Without fontconfig the system's fonts are chosen by the table, whose family sets a
    /// weight it has no face of in its nearest: cosmic-text alone looks past a family without
    /// the weight, and ended in the first face of any (the JP one here, a serif one where
    /// the report came from).
    #[test]
    fn without_a_matcher_the_tables_family_sets_a_weight_it_lacks() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fonts");
        for weight in [100, 400, 600, 900] {
            let mut library = FontLibrary::matched(Arc::new(NoFontconfig), "zh_CN.UTF-8");
            library.system_dir = Some(dir.clone());
            assert_eq!(
                faces_of(&library, "端", weight),
                ["NotoSansCJKsc-Regular"],
                "{weight}"
            );
        }
        let mut library = FontLibrary::system("zh_CN.UTF-8");
        library.system_dir = Some(dir);
        assert_eq!(faces_of(&library, "k", 600), ["NotoSans-Bold"]);
        assert_eq!(faces_of(&library, "k", 500), ["NotoSans-Regular"]);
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
