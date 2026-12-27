// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (ADR-031 decision 20): a run's parts are set in the faces a [`FontMatcher`] names, in
//! its order. The matcher here is a list and the fonts are the bundled ones
//! (tests/fonts/README.md): no test asks the machine's fontconfig.

mod common;

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::Duration;

use koke_text::{
    FaceSpan, Families, FontFace, FontFamily, FontLibrary, FontMatcher, FontQuery, MatchError,
    Overflow, SlotKey, TextRequest, TextStyle, TextWorker, Typesetter, TypesetterLimits,
    WorkerLimits,
};

use common::{fonts_dir, title};

const SANS: &str = "NotoSans-Regular.subset.ttf";
const SANS_BOLD: &str = "NotoSans-Bold.subset.ttf";
const JP: &str = "NotoSansCJKjp-Regular.subset.otf";
const SC: &str = "NotoSansCJKsc-Regular.subset.otf";
const EMOJI: &str = "NotoColorEmoji.subset.ttf";

/// Answers by the first family asked for, with the bundled files it lists (`#1`: a
/// collection's second face); a family it does not list cannot be matched.
#[derive(Debug, Default)]
struct Listed {
    orders: Vec<(&'static str, Vec<&'static str>)>,
    asked: Mutex<Vec<(FontQuery, ThreadId)>>,
}

impl Listed {
    fn new(orders: &[(&'static str, &[&'static str])]) -> Arc<Self> {
        Arc::new(Self {
            orders: (orders.iter())
                .map(|(family, files)| (*family, files.to_vec()))
                .collect(),
            asked: Mutex::default(),
        })
    }

    /// The queries whose first family is `family`.
    fn asked(&self, family: &str) -> Vec<FontQuery> {
        (self.asked.lock().unwrap().iter())
            .map(|(query, _)| query.clone())
            .filter(|query| query.families[0] == family)
            .collect()
    }
}

impl FontMatcher for Listed {
    fn faces(&self, query: &FontQuery) -> Result<Vec<FontFace>, MatchError> {
        (self.asked.lock().unwrap()).push((query.clone(), std::thread::current().id()));
        let (_, files) = (self.orders.iter())
            .find(|(family, _)| *family == query.families[0])
            .ok_or_else(|| MatchError::new(format!("no {:?}", query.families)))?;
        Ok(files
            .iter()
            .map(|file| {
                let (path, index) = file.split_once('#').unwrap_or((file, "0"));
                FontFace {
                    path: fonts_dir().join(path),
                    index: index.parse().expect("a face's index"),
                    weight: if *file == SANS_BOLD { 700 } else { 400 },
                }
            })
            .collect())
    }
}

fn typesetter(matcher: &Arc<Listed>, locale: &str) -> Typesetter {
    let library = FontLibrary::matched(matcher.clone(), locale);
    Typesetter::load(&library, TypesetterLimits::default())
}

fn style(family: FontFamily, weight: u16) -> TextStyle {
    TextStyle::new(family, 20.0, weight, Overflow::Ellipsis)
}

fn named(family: &str) -> TextStyle {
    style(FontFamily::Named(family.into()), 400)
}

/// The faces of `text`'s parts, in the line's order, with each part's text.
fn parts(t: &mut Typesetter, text: &str, style: &TextStyle) -> Vec<(String, String)> {
    let shape = t.shape(text, style, f32::INFINITY);
    let spans = t.face_spans(shape.id).expect("the shape is cached");
    (spans.into_iter())
        .map(|FaceSpan { bytes, face }| (text[bytes].to_owned(), face))
        .collect()
}

fn owned(parts: &[(&str, &str)]) -> Vec<(String, String)> {
    (parts.iter())
        .map(|(text, face)| ((*text).to_owned(), (*face).to_owned()))
        .collect()
}

/// The matcher's order decides, not a table of names: SC comes before JP here, and nothing
/// tells of a JP face of the family.
#[test]
fn each_character_is_set_in_the_first_face_of_the_order_that_has_it() {
    let matcher = Listed::new(&[("sans-serif", &[SANS, SC, JP])]);
    let mut t = typesetter(&matcher, "ja_JP.UTF-8");
    assert_eq!(
        parts(&mut t, "端末 — kokeWM 直", &title()),
        owned(&[
            ("端末", "NotoSansCJKsc-Regular"),
            (" — kokeWM ", "NotoSans-Regular"),
            ("直", "NotoSansCJKsc-Regular"),
        ])
    );
}

/// The report's case: a weight the CJK family has no face of (600) asks the matcher for that
/// weight and takes the faces it names, whatever their own weights are.
#[test]
fn a_weight_a_family_lacks_is_set_in_the_face_the_matcher_names() {
    let matcher = Listed::new(&[("sans-serif", &[SANS_BOLD, SC, JP])]);
    let mut t = typesetter(&matcher, "ja_JP.UTF-8");
    assert_eq!(
        parts(&mut t, "端末 kokeWM", &style(FontFamily::SansSerif, 600)),
        owned(&[
            ("端末", "NotoSansCJKsc-Regular"),
            (" kokeWM", "NotoSans-Bold"),
        ])
    );
    let query = FontQuery {
        families: vec!["sans-serif".into()],
        weight: 600,
        language: "ja-JP".into(),
    };
    assert!(matcher.asked("sans-serif").contains(&query));
}

/// A configured family comes before the generic one it stands for; a family by name is asked
/// for alone.
#[test]
fn a_configured_family_is_asked_for_before_the_generic_one() {
    let matcher = Listed::new(&[
        ("sans-serif", &[SANS]),
        ("serif", &[SANS]),
        ("Iosevka", &[SANS]),
        ("Inter", &[SANS]),
    ]);
    let families = Families {
        monospace: Some("Iosevka".into()),
        ..Families::default()
    };
    let library = FontLibrary::matched(matcher.clone(), "ja_JP.UTF-8").with_families(families);
    let mut t = Typesetter::load(&library, TypesetterLimits::default());
    for family in [
        FontFamily::Monospace,
        FontFamily::Serif,
        FontFamily::Named("Inter".into()),
    ] {
        t.shape("k", &style(family, 400), f32::INFINITY);
    }
    let families = |first: &str| matcher.asked(first)[0].families.clone();
    assert_eq!(families("Iosevka"), ["Iosevka", "monospace"]);
    assert_eq!(families("serif"), ["serif"]);
    assert_eq!(families("Inter"), ["Inter"]);
}

/// The regional faces of one of Noto's CJK collections hold the same characters, so an order
/// names only one of them, whichever: a text of a CJK language is set in the forms of its own.
/// A language without such forms, and a family asked for by name, take the face named.
#[test]
fn a_regional_cjk_face_is_the_languages() {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("matched-cjk.ttc");
    std::fs::write(&path, collection(&[JP, SC])).expect("the collection");
    let sc = path.to_str().expect("UTF-8").to_owned() + "#1";
    let sc: &'static str = sc.leak();
    let orders: &[(&'static str, &[&'static str])] =
        &[("sans-serif", &[SANS, sc]), ("noto sans cjk sc", &[sc])];
    for (locale, face) in [
        ("ja_JP.UTF-8", "NotoSansCJKjp-Regular"),
        ("zh_CN.UTF-8", "NotoSansCJKsc-Regular"),
        ("en_US.UTF-8", "NotoSansCJKsc-Regular"),
    ] {
        let mut t = typesetter(&Listed::new(orders), locale);
        assert_eq!(parts(&mut t, "直", &title()), owned(&[("直", face)]));
        assert_eq!(
            parts(&mut t, "直k", &named("noto sans cjk sc")),
            owned(&[("直k", "NotoSansCJKsc-Regular")])
        );
    }
}

/// A TrueType collection of the bundled fonts `files`: their table directories, whose
/// offsets count from the collection's start, before their bytes.
fn collection(files: &[&str]) -> Vec<u8> {
    let fonts: Vec<Vec<u8>> = (files.iter())
        .map(|file| std::fs::read(fonts_dir().join(file)).expect("a bundled font"))
        .collect();
    let u32_at = |font: &[u8], at: usize| u32::from_be_bytes(font[at..at + 4].try_into().unwrap());
    let mut out = b"ttcf\0\x01\0\0".to_vec();
    out.extend((fonts.len() as u32).to_be_bytes());
    let mut start = out.len() + 4 * fonts.len();
    for font in &fonts {
        out.extend((start as u32).to_be_bytes());
        start += font.len();
    }
    for mut font in fonts {
        let base = out.len() as u32;
        let tables = u16::from_be_bytes([font[4], font[5]]) as usize;
        for record in (0..tables).map(|table| 12 + 16 * table) {
            let offset = u32_at(&font, record + 8) + base;
            font[record + 8..record + 12].copy_from_slice(&offset.to_be_bytes());
        }
        out.extend(font);
    }
    out
}

/// The characters of a conjunct are one character to a reader, set in one face: the first that
/// has all of them, not the first of the order for its beginning.
#[test]
fn a_conjunct_is_set_in_the_one_face_that_has_all_of_it() {
    let half = with_characters(SANS, "conjunct-half.ttf", "\u{915}\u{94D}");
    let whole = with_characters(SANS_BOLD, "conjunct-whole.ttf", "\u{915}\u{94D}\u{937}");
    let matcher = Listed::new(&[("sans-serif", &[SANS, half, whole])]);
    let mut t = typesetter(&matcher, "hi_IN.UTF-8");
    let text = "\u{915}\u{94D}\u{937}";
    let shape = t.shape(text, &title(), f32::INFINITY);
    assert_eq!(
        (parts(&mut t, text, &title()), shape.missing_glyphs),
        (owned(&[(text, "NotoSans-Bold")]), false)
    );
}

/// So is what combines into one character: a kana and its voiced mark, emoji joined into one. A
/// kanji's variation selector asks nothing of a face.
#[test]
fn a_combined_character_is_set_in_the_one_face_that_has_all_of_it() {
    let half = with_characters(SANS, "combined-half.ttf", "か端👩");
    let whole = with_characters(SANS_BOLD, "combined-whole.ttf", "か\u{3099}端👩\u{200D}💻");
    let matcher = Listed::new(&[("sans-serif", &[SANS, half, whole])]);
    let mut t = typesetter(&matcher, "ja_JP.UTF-8");
    for (character, face) in [
        ("か\u{3099}", "NotoSans-Bold"),
        ("👩\u{200D}💻", "NotoSans-Bold"),
        ("端\u{E0100}", "NotoSans-Regular"),
    ] {
        let text = format!("端{character}端");
        let shape = t.shape(&text, &title(), f32::INFINITY);
        let parts = parts(&mut t, &text, &title());
        let set = parts.iter().find(|(part, _)| part.contains(character));
        assert_eq!(set.map(|(_, face)| &**face), Some(face), "{parts:?}");
        assert!(!shape.missing_glyphs, "{parts:?}");
    }
}

/// The bundled font `file` as `name`, which has `characters` alone, each with the glyph of an
/// `A`: its bytes, then a character map in place of its own.
fn with_characters(file: &str, name: &str, characters: &str) -> &'static str {
    let mut font = std::fs::read(fonts_dir().join(file)).expect("a bundled font");
    let a = swash::FontRef::from_index(&font, 0).expect("a font");
    let glyph = u32::from(a.charmap().map('A'));
    // The groups are looked up in the order of their characters.
    let characters: BTreeSet<char> = characters.chars().collect();
    let groups: Vec<u8> = (characters.into_iter().map(u32::from))
        .flat_map(|c| [c, c, glyph].map(u32::to_be_bytes).concat())
        .collect();
    let count = groups.len() as u32 / 12;
    // Version 0, one table: Unicode's full repertoire (3, 10), of format 12.
    let mut map: Vec<u8> = [0_u16, 1, 3, 10].map(u16::to_be_bytes).concat();
    map.extend(
        [12, 12 << 16, 16 + 12 * count, 0, count]
            .map(u32::to_be_bytes)
            .concat(),
    );
    map.extend(groups);
    let tables = u16::from_be_bytes([font[4], font[5]]) as usize;
    let record = (0..tables)
        .map(|table| 12 + 16 * table)
        .find(|&at| &font[at..at + 4] == b"cmap")
        .expect("a character map");
    font.resize(font.len().next_multiple_of(4), 0);
    let at = font.len() as u32;
    font[record + 8..record + 12].copy_from_slice(&at.to_be_bytes());
    font[record + 12..record + 16].copy_from_slice(&(map.len() as u32).to_be_bytes());
    font.extend(map);
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, font).expect("the font");
    path.to_str().expect("UTF-8").to_owned().leak()
}

/// An emoji is set in the first face of `emoji`, before the style's order; with a text
/// selector (U+FE0E) it is a character of the style's as any other.
#[test]
fn an_emoji_is_set_in_the_emoji_face() {
    let matcher = Listed::new(&[("sans-serif", &[SANS, JP]), ("emoji", &[EMOJI])]);
    let mut t = typesetter(&matcher, "ja_JP.UTF-8");
    assert_eq!(
        parts(&mut t, "k🟥🟦W", &title()),
        owned(&[
            ("k", "NotoSans-Regular"),
            ("🟥🟦", "NotoColorEmoji"),
            ("W", "NotoSans-Regular"),
        ])
    );
    let text = t.shape("🟥\u{FE0E}", &title(), f32::INFINITY);
    assert!(text.missing_glyphs, "no face of the style's order has it");
}

/// A character no face has does not stop the rest of the run, nor does a file that is gone.
#[test]
fn a_character_or_a_file_that_is_not_there_leaves_the_rest_set() {
    let matcher = Listed::new(&[("sans-serif", &["gone.ttf", SANS, JP])]);
    let mut t = typesetter(&matcher, "ja_JP.UTF-8");
    let shape = t.shape("k\u{0E01}端", &title(), f32::INFINITY);
    assert!(shape.missing_glyphs);
    assert_eq!(
        parts(&mut t, "k端", &title()),
        owned(&[("k", "NotoSans-Regular"), ("端", "NotoSansCJKjp-Regular")])
    );
}

/// A style whose faces are all gone is set as one that cannot be matched, in the regular
/// sans-serif's: not left out, and not asked for again.
#[test]
fn a_style_of_which_no_file_is_there_is_set_in_the_regular_faces() {
    let matcher = Listed::new(&[("sans-serif", &[SANS, JP]), ("Gone", &["gone.ttf"])]);
    let mut t = typesetter(&matcher, "ja_JP.UTF-8");
    let gone = style(FontFamily::Named("Gone".into()), 600);
    let regular = t.shape("Ag", &title(), f32::INFINITY);
    let shape = t.shape("Ag", &gone, f32::INFINITY);
    assert_eq!(shape.natural_width, regular.natural_width);
    assert!(shape.natural_width > 0.0);
    assert_eq!(
        parts(&mut t, "k端", &gone),
        owned(&[("k", "NotoSans-Regular"), ("端", "NotoSansCJKjp-Regular")])
    );
    assert_eq!(matcher.asked("Gone").len(), 1);
}

/// What has no glyph of its own (a control, a zero width space) breaks no part and is not
/// missing.
#[test]
fn characters_without_a_glyph_are_set_in_the_first_face() {
    let matcher = Listed::new(&[("sans-serif", &[SANS, JP])]);
    let mut t = typesetter(&matcher, "ja_JP.UTF-8");
    let text = "ko\u{200B}ke\u{AD}W\u{2066}M\u{2069}";
    assert!(!t.shape(text, &title(), f32::INFINITY).missing_glyphs);
    assert_eq!(parts(&mut t, text, &title())[0].1, "NotoSans-Regular");
    assert_eq!(parts(&mut t, text, &title()).len(), 1);
}

/// A bound on the font files read smaller than one run needs: they are dropped and read again
/// between shapes, and the runs stay in the same faces.
#[test]
fn the_faces_stay_when_the_font_files_are_read_again() {
    let matcher = Listed::new(&[("sans-serif", &[SANS, JP])]);
    let library = FontLibrary::matched(matcher.clone(), "ja_JP.UTF-8");
    let mut limits = TypesetterLimits::default();
    limits.fonts.count = 1;
    let mut t = Typesetter::load(&library, limits);
    for text in ["端k", "末k", "直k"] {
        assert_eq!(
            parts(&mut t, text, &title()),
            owned(&[
                (&text[..3], "NotoSansCJKjp-Regular"),
                ("k", "NotoSans-Regular"),
            ])
        );
    }
    assert_eq!(matcher.asked("sans-serif").len(), 1);
}

/// Loading the fonts again asks again: the configuration may have changed.
#[test]
fn a_reload_asks_the_matcher_again() {
    let first = Listed::new(&[("sans-serif", &[SANS, JP])]);
    let second = Listed::new(&[("sans-serif", &[SANS, SC])]);
    let mut t = typesetter(&first, "ja_JP.UTF-8");
    assert_eq!(t.faces(), 2);
    parts(&mut t, "端", &title());
    t.reload(&FontLibrary::matched(second, "ja_JP.UTF-8"));
    assert_eq!(
        parts(&mut t, "端", &title()),
        owned(&[("端", "NotoSansCJKsc-Regular")])
    );
}

/// The ellipsis and the baseline are the style's first face's, whichever face the run begins
/// with.
#[test]
fn the_ellipsis_and_the_baseline_are_the_first_faces() {
    let matcher = Listed::new(&[("sans-serif", &[SANS, JP])]);
    let mut t = typesetter(&matcher, "ja_JP.UTF-8");
    let text = "端末端末端末端末";
    let whole = t.shape(text, &title(), f32::INFINITY);
    assert_eq!(
        whole.baseline,
        t.shape("Ag", &title(), f32::INFINITY).baseline
    );
    assert_eq!(whole.natural_width, 8.0 * 20.0);
    let cut = t.shape(text, &title(), 100.0);
    assert!(cut.ellipsized && cut.width <= 100.0, "{cut:?}");
    let spans = t.face_spans(cut.id).expect("cached");
    let faces: Vec<&str> = spans.iter().map(|span| span.face.as_str()).collect();
    assert_eq!(faces, ["NotoSansCJKjp-Regular", "NotoSans-Regular"]);
    assert_eq!(spans[0].bytes, 0.."端末端末".len());
    let none = t.shape(text, &title(), 17.0);
    let spans = t.face_spans(none.id).expect("cached");
    assert_eq!(
        (spans.len(), spans[0].face.as_str()),
        (1, "NotoSans-Regular")
    );
    assert!(spans[0].bytes.end <= text.len(), "{spans:?}");
}

/// A style's order is asked for once; a style that cannot be matched is set by the order the
/// fonts were loaded with.
#[test]
fn a_styles_order_is_asked_for_once() {
    let matcher = Listed::new(&[("sans-serif", &[SANS, JP])]);
    let mut t = typesetter(&matcher, "ja_JP.UTF-8");
    for text in ["端", "末", "k"] {
        t.shape(text, &title(), f32::INFINITY);
        assert_eq!(
            parts(&mut t, "k端", &named("Unknown")),
            owned(&[("k", "NotoSans-Regular"), ("端", "NotoSansCJKjp-Regular")])
        );
    }
    assert_eq!(matcher.asked("sans-serif").len(), 1);
    assert_eq!(matcher.asked("Unknown").len(), 1);
}

/// However many styles are used, in turn and again and again, none is asked for twice: those
/// past the most that are asked for are set as one that cannot be matched. An emoji's faces are
/// asked for all the same.
#[test]
fn more_styles_than_are_asked_for_are_asked_for_once() {
    let matcher = Listed::new(&[("sans-serif", &[SANS, SANS_BOLD]), ("emoji", &[EMOJI])]);
    let mut t = typesetter(&matcher, "ja_JP.UTF-8");
    for round in 0..2 {
        for weight in 401..=433 {
            for family in [FontFamily::SansSerif, FontFamily::Named("Unknown".into())] {
                let text = format!("k{round}");
                assert_eq!(
                    parts(&mut t, &text, &style(family, weight)),
                    owned(&[(&text, "NotoSans-Regular")])
                );
            }
        }
        assert_eq!(
            parts(&mut t, &"🟥".repeat(round + 1), &title())[0].1,
            "NotoColorEmoji"
        );
    }
    let asked = matcher.asked.lock().unwrap();
    let queries: Vec<&FontQuery> = asked.iter().map(|(query, _)| query).collect();
    let twice = (queries.iter().enumerate()).find(|(at, query)| queries[..*at].contains(query));
    assert_eq!(twice, None, "of {}", queries.len());
}

/// Matching is slow work, as loading is: only the worker's thread asks (ADR-031 decision 18).
#[test]
fn only_the_workers_thread_asks_the_matcher() {
    let matcher = Listed::new(&[("sans-serif", &[SANS, JP])]);
    let library = FontLibrary::matched(matcher.clone(), "ja_JP.UTF-8");
    let mut worker = TextWorker::spawn(library, WorkerLimits::default()).expect("a worker");
    let request = TextRequest {
        text: "端末 k".into(),
        style: style(FontFamily::SansSerif, 600),
        max_width: f32::INFINITY,
        raster: None,
    };
    worker.request(SlotKey { owner: 1, run: 0 }, request);
    let answered = (0..10_000).any(|_| {
        std::thread::sleep(Duration::from_millis(1));
        !worker.poll().results.is_empty()
    });
    assert!(answered, "no result came");
    let asked = matcher.asked.lock().unwrap();
    assert!(asked.iter().any(|(query, _)| query.weight == 600));
    let here = std::thread::current().id();
    assert!(asked.iter().all(|(_, thread)| *thread != here));
}
