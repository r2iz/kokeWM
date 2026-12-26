// SPDX-License-Identifier: GPL-3.0-or-later
//! The faces that set a text under a [`FontMatcher`]: each part of it in the first face of the
//! style's order that has its characters (ADR-031 decision 20). cosmic-text then sets each
//! part in the face chosen here and looks for no other.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cosmic_text::{Attrs, Fallback, Family, FontSystem, Weight, fontdb};
use swash::FontRef;
use unicode_script::Script;

use crate::coverage::{Character, characters};
use crate::emoji::is_emoji;
use crate::fonts::{Families, cjk_region};
use crate::matching::{FontFace, FontMatcher, FontQuery, MatchError};
use crate::style::{FontFamily, TextStyle};

/// The orders kept; past them all are asked for again as styles need them.
const MAX_ORDERS: usize = 64;

/// The family every chosen face has, which cosmic-text's fallback must never look at.
const CHOSEN: &str = "\u{0}chosen";

/// The orders a matcher gave, and the faces of them that text was set in.
pub(crate) struct MatchedFaces {
    matcher: Arc<dyn FontMatcher>,
    families: Families,
    language: String,
    /// `sans-serif`'s, regular: the order of a style the matcher names no faces for.
    base: Arc<[FontFace]>,
    orders: HashMap<FontQuery, Option<Arc<[FontFace]>>>,
    files: FontFiles,
    /// What the font system knows each face chosen by.
    chosen: HashMap<FontFace, (fontdb::ID, Arc<str>)>,
}

/// A part of a text and the one face that sets it.
#[derive(Clone, Debug)]
pub(crate) struct FaceRun {
    pub(crate) bytes: Range<usize>,
    family: Arc<str>,
    weight: u16,
}

impl FaceRun {
    /// cosmic-text's attributes that name the face.
    pub(crate) fn attrs(&self) -> Attrs<'_> {
        Attrs::new()
            .family(Family::Name(&self.family))
            .weight(Weight(self.weight))
    }

    pub(crate) fn same_face(&self, other: &Self) -> bool {
        (&self.family, self.weight) == (&other.family, other.weight)
    }
}

/// A character and the face that has the most of it so far, the first of equals.
struct Part<'a> {
    character: Character,
    emoji: bool,
    face: Option<&'a FontFace>,
    covered: usize,
}

impl Part<'_> {
    fn is_whole(&self) -> bool {
        self.covered == self.character.needs()
    }
}

impl MatchedFaces {
    /// The faces `matcher` names, and the font system they are set with. An error when it
    /// names none that can be read.
    pub(crate) fn load(
        matcher: Arc<dyn FontMatcher>,
        families: Families,
        language: String,
    ) -> Result<(FontSystem, Self), MatchError> {
        let query = FontQuery {
            families: families.asked_for(&FontFamily::SansSerif),
            weight: 400,
            language: language.clone(),
        };
        let base: Arc<[FontFace]> = matcher.faces(&query)?.into();
        let mut fonts = font_system(language.clone(), fontdb::Database::new());
        let mut faces = Self {
            matcher,
            families,
            language,
            base: base.clone(),
            orders: HashMap::from([(query, Some(base.clone()))]),
            files: FontFiles::default(),
            chosen: HashMap::new(),
        };
        if faces.first_readable(&mut fonts, &base).is_none() {
            return Err(MatchError::new("no face that can be read"));
        }
        Ok((fonts, faces))
    }

    /// The faces of the order the fonts were loaded with.
    pub(crate) fn len(&self) -> usize {
        self.base.len()
    }

    /// The faces that set `text` in `style`, part by part (all of its bytes, in order); none
    /// when no face can be read any more.
    pub(crate) fn set(
        &mut self,
        fonts: &mut FontSystem,
        text: &str,
        style: &TextStyle,
    ) -> Vec<FaceRun> {
        let query = FontQuery {
            families: self.families.asked_for(style.family()),
            weight: style.weight(),
            language: self.language.clone(),
        };
        let order = self.order(&query).unwrap_or_else(|| self.base.clone());
        let Some((first, first_family)) = self.first_readable(fonts, &order) else {
            return Vec::new();
        };
        let mut parts: Vec<Part<'_>> = (characters(text).into_iter())
            .map(|character| Part {
                emoji: is_emoji(&text[character.bytes.clone()]),
                character,
                face: None,
                covered: 0,
            })
            .collect();
        let emoji = if parts.iter().any(|part| part.emoji) {
            self.order(&FontQuery {
                families: vec!["emoji".to_owned()],
                weight: 400,
                language: "und-zsye".to_owned(),
            })
        } else {
            None
        };
        if let Some(face) = emoji.as_deref().and_then(<[_]>::first) {
            self.files
                .cover(face, parts.iter_mut().filter(|part| part.emoji));
        }
        for face in &*order {
            if parts.iter().all(Part::is_whole) {
                break;
            }
            self.files
                .cover(face, parts.iter_mut().filter(|part| !part.is_whole()));
        }
        let mut runs: Vec<(Range<usize>, &FontFace)> = Vec::new();
        for Part {
            character, face, ..
        } in parts
        {
            let face = face.unwrap_or(first);
            match runs.last_mut() {
                Some((bytes, same)) if *same == face || character.needs() == 0 => {
                    bytes.end = character.bytes.end;
                }
                _ => runs.push((character.bytes, face)),
            }
        }
        (runs.into_iter())
            .map(|(bytes, face)| {
                let face = self.regional(face, &query);
                let family = self.choose(fonts, &face);
                FaceRun {
                    bytes,
                    weight: family.as_ref().map_or(first.weight, |_| face.weight),
                    family: family.unwrap_or_else(|| first_family.clone()),
                }
            })
            .collect()
    }

    /// The matcher's order for `query`, asked for once; none when it names no faces.
    fn order(&mut self, query: &FontQuery) -> Option<Arc<[FontFace]>> {
        if let Some(order) = self.orders.get(query) {
            return order.clone();
        }
        let order = match self.matcher.faces(query) {
            Ok(faces) if faces.is_empty() => None,
            Ok(faces) => Some(Arc::from(faces)),
            Err(error) => {
                tracing::warn!(families = ?query.families, weight = query.weight, %error,
                    "a style's fonts could not be matched: they are the regular sans-serif's");
                None
            }
        };
        if self.orders.len() >= MAX_ORDERS {
            self.orders.clear();
        }
        self.orders.insert(query.clone(), order.clone());
        order
    }

    /// The first face of `order` that can be read, and its family in `fonts`.
    fn first_readable<'a>(
        &mut self,
        fonts: &mut FontSystem,
        order: &'a [FontFace],
    ) -> Option<(&'a FontFace, Arc<str>)> {
        (order.iter()).find_map(|face| Some((face, self.choose(fonts, face)?)))
    }

    /// `face`, or in its place the face of its collection with the language's own forms: an
    /// order names one of Noto's regional CJK faces, whichever comes first, since all of them
    /// have the same characters. A family `query` asks for by name stays.
    fn regional(&mut self, face: &FontFace, query: &FontQuery) -> FontFace {
        let own = cjk_region(&self.language)
            .and_then(|region| self.files.of_region(face, region, &query.families));
        FontFace {
            index: own.unwrap_or(face.index),
            ..face.clone()
        }
    }

    /// Makes `face` one of the font system's: the family it has there, or none when it
    /// cannot be read.
    fn choose(&mut self, fonts: &mut FontSystem, face: &FontFace) -> Option<Arc<str>> {
        let weight = Weight(face.weight);
        if !self.chosen.contains_key(face) {
            let family = format!("{}#{}@{}", face.path.display(), face.index, face.weight);
            let names = [family.as_str(), CHOSEN];
            let info = fontdb::FaceInfo {
                families: names
                    .map(|name| (name.to_owned(), fontdb::Language::English_UnitedStates))
                    .into(),
                // The weight asked for finds the face, and sets a variable font's axis.
                weight,
                ..self.files.info(face)?.clone()
            };
            let id = fonts.db_mut().push_face_info(info);
            self.chosen.insert(face.clone(), (id, family.into()));
        }
        let (id, family) = &self.chosen[face];
        // cosmic-text panics on a run whose one face cannot be read.
        fonts.get_font(*id, weight)?;
        Some(family.clone())
    }
}

/// The font files looked into, each mapped only while it is.
#[derive(Default)]
struct FontFiles {
    db: fontdb::Database,
    /// A file's faces, read at the first look (none in a file that cannot be).
    faces: HashMap<PathBuf, Vec<fontdb::ID>>,
}

impl FontFiles {
    fn of_file(&mut self, path: &Path) -> impl Iterator<Item = &fontdb::FaceInfo> {
        if !self.faces.contains_key(path) {
            let ids = (self.db).load_font_source(fontdb::Source::File(path.to_owned()));
            self.faces.insert(path.to_owned(), ids.to_vec());
        }
        let Self { db, faces } = self;
        faces[path].iter().filter_map(|&id| db.face(id))
    }

    fn info(&mut self, face: &FontFace) -> Option<&fontdb::FaceInfo> {
        self.of_file(&face.path)
            .find(|info| info.index == face.index)
    }

    /// The index of `region`'s face in the collection of `face`, a regional CJK face of
    /// Noto's; none when `face` is not one, or is of a family `kept` (in any case, as
    /// fontconfig reads a name).
    fn of_region(&mut self, face: &FontFace, region: &str, kept: &[String]) -> Option<u32> {
        let families = &self.info(face)?.families;
        let is_kept = |family: &str| kept.iter().any(|kept| kept.eq_ignore_ascii_case(family));
        if families.iter().any(|(family, _)| is_kept(family)) {
            return None;
        }
        let noto = families.iter().find_map(|(family, _)| {
            let (noto, _) = family.rsplit_once(' ')?;
            (noto.starts_with("Noto ") && noto.ends_with(" CJK")).then_some(noto)
        })?;
        let own = format!("{noto} {region}");
        self.of_file(&face.path)
            .find(|info| info.families.iter().any(|(family, _)| *family == own))
            .map(|info| info.index)
    }

    /// Takes `face` for each of `parts` that it has more of than the faces before it.
    fn cover<'a, 'p>(&mut self, face: &'a FontFace, parts: impl Iterator<Item = &'p mut Part<'a>>)
    where
        'a: 'p,
    {
        let Some(id) = self.info(face).map(|info| info.id) else {
            return;
        };
        self.db.with_face_data(id, |data, index| {
            let Some(font) = FontRef::from_index(data, index as usize) else {
                return;
            };
            let glyphs = font.charmap();
            for part in parts {
                let covered = part.character.covered(|c| glyphs.map(c) != 0);
                if covered > part.covered {
                    (part.face, part.covered) = (Some(face), covered);
                }
            }
        });
    }
}

/// A font system over `db`'s chosen faces that looks for no other face than a part's own.
pub(crate) fn font_system(locale: String, db: fontdb::Database) -> FontSystem {
    FontSystem::new_with_locale_and_db_and_fallback(locale, db, NoFallback)
}

struct NoFallback;

impl Fallback for NoFallback {
    fn common_fallback(&self) -> &[&'static str] {
        &[]
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        &[CHOSEN]
    }

    fn script_fallback(&self, _script: Script, _locale: &str) -> &[&'static str] {
        &[]
    }
}
