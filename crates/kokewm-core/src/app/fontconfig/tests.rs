// SPDX-License-Identifier: GPL-3.0-or-later
//! fontconfig's own `fc-match` over the bundled fonts, with a configuration of the test's
//! alone: neither the system's configuration nor its fonts.

use std::path::Path;
use std::sync::Arc;

use koke_text::{FontFamily, FontLibrary, Overflow, TextStyle, Typesetter, TypesetterLimits};

use super::*;

fn query(families: &[&str], weight: u16) -> FontQuery {
    FontQuery {
        families: families.iter().map(|name| (*name).to_owned()).collect(),
        weight,
        language: "ja-JP".into(),
    }
}

/// A fonts.conf of `rules` over the bundled fonts, and its cache.
#[derive(Debug)]
struct Configured(tempfile::TempDir);

impl Configured {
    fn new(rules: &str) -> Self {
        let dir = tempfile::tempdir().expect("a directory");
        let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../koke-text/tests/fonts");
        let (fonts, cache) = (fonts.display(), dir.path().join("cache"));
        let conf = format!(
            "<fontconfig><dir>{fonts}</dir><cachedir>{}</cachedir>{rules}</fontconfig>",
            cache.display()
        );
        std::fs::write(dir.path().join("fonts.conf"), conf).expect("the configuration");
        Self(dir)
    }

    fn env(&self) -> Vec<(OsString, OsString)> {
        let conf = self.0.path().join("fonts.conf");
        vec![
            ("PATH".into(), std::env::var_os("PATH").expect("a PATH")),
            ("FONTCONFIG_FILE".into(), conf.into()),
        ]
    }

    /// The files of the faces for `query`, in order.
    fn files(&self, query: &FontQuery) -> Vec<String> {
        let faces = faces_in(query, self.env()).expect("fc-match (the package fontconfig) runs");
        (faces.iter())
            .map(|face| {
                face.path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect()
    }
}

impl FontMatcher for Configured {
    fn faces(&self, query: &FontQuery) -> Result<Vec<FontFace>, MatchError> {
        faces_in(query, self.env()).map_err(MatchError::new)
    }
}

fn prefer(family: &str, to: &str, families: &[&str]) -> String {
    let families: String = (families.iter())
        .map(|name| format!("<string>{name}</string>"))
        .collect();
    format!(
        r#"<match target="pattern"><test name="family"><string>{family}</string></test>
        <edit name="family" mode="{to}" binding="strong">{families}</edit></match>"#
    )
}

const SANS: &str = "NotoSans-Regular.subset.ttf";
const SANS_BOLD: &str = "NotoSans-Bold.subset.ttf";
const JP: &str = "NotoSansCJKjp-Regular.subset.otf";
const SC: &str = "NotoSansCJKsc-Regular.subset.otf";

/// The order is fontconfig's by the user's rules, and so is each generic family's.
#[test]
fn the_faces_are_in_the_order_of_the_fonts_conf() {
    let conf = Configured::new(
        &(prefer("sans-serif", "prepend", &["Noto Sans", "Noto Sans CJK SC"])
            + &prefer("monospace", "prepend", &["Noto Sans CJK JP"])),
    );
    assert_eq!(conf.files(&query(&["sans-serif"], 400))[..2], [SANS, SC]);
    assert_eq!(conf.files(&query(&["monospace"], 400))[0], JP);
    assert_eq!(
        conf.files(&query(&["Noto Sans CJK JP", "sans-serif"], 400))[..2],
        [JP, SANS],
        "a configured family comes before the generic one's"
    );
    let bold = faces_in(&query(&["sans-serif"], 600), conf.env()).expect("the faces");
    assert!(bold[0].path.ends_with(SANS_BOLD), "{bold:?}");
    assert_eq!((bold[0].index, bold[0].weight), (0, 700));
    assert!(bold[1].path.ends_with(SC), "{bold:?}");
}

/// The report: Japanese at 600, a weight Noto's CJK families lack, is in the family that
/// fontconfig has first for it.
#[test]
fn a_text_is_set_in_fontconfigs_faces() {
    let conf = Configured::new(&prefer(
        "sans-serif",
        "prepend",
        &["Noto Sans", "Noto Sans CJK SC"],
    ));
    let library = FontLibrary::matched(Arc::new(conf), "ja_JP.UTF-8");
    let mut typesetter = Typesetter::load(&library, TypesetterLimits::default());
    for (weight, latin) in [(400, "NotoSans-Regular"), (600, "NotoSans-Bold")] {
        let style = TextStyle::new(FontFamily::SansSerif, 20.0, weight, Overflow::Ellipsis);
        let shape = typesetter.shape("端末 kokeWM", &style, f32::INFINITY);
        let spans = typesetter
            .face_spans(shape.id)
            .expect("the shape is cached");
        let faces: Vec<&str> = spans.iter().map(|span| span.face.as_str()).collect();
        assert_eq!(faces, ["NotoSansCJKsc-Regular", latin], "{weight}");
    }
}

/// A family's name reaches fontconfig as it is, whatever a pattern would read in it.
#[test]
fn a_familys_name_is_not_read_as_a_pattern() {
    let name = r"A-1:weight=0,b\c";
    let conf = Configured::new(
        &(prefer("sans-serif", "prepend", &["Noto Sans"])
            + &prefer(name, "assign", &["Noto Sans CJK SC"])),
    );
    assert_eq!(conf.files(&query(&[name], 400))[0], SC);
    assert_eq!(
        conf.files(&query(&["-s", "sans-serif"], 400))[0],
        SANS,
        "nor as an option"
    );
}

/// No font in the configuration is an error, by which koke-text falls back.
#[test]
fn a_configuration_without_fonts_is_an_error() {
    let conf = Configured::new("<selectfont><rejectfont><glob>*</glob></rejectfont></selectfont>");
    let none = faces_in(&query(&["sans-serif"], 400), conf.env());
    assert!(matches!(none, Err(FcMatchError::Failed { .. })), "{none:?}");
}

#[test]
fn a_line_names_a_face_and_its_weight() {
    let face = |line: &str| face(line.as_bytes(), 600);
    let at = |path: &str, index, weight| {
        Some(FontFace {
            path: path.into(),
            index,
            weight,
        })
    };
    assert_eq!(face("0\t80\t/f/a b.ttf"), at("/f/a b.ttf", 0, 400));
    assert_eq!(face("9\t200\t/f/c.ttc"), at("/f/c.ttc", 9, 700));
    assert_eq!(face("262146\t180\t/f/v.ttf"), at("/f/v.ttf", 2, 600));
    assert_eq!(face("0\t[0 210]\t/f/v.ttf"), at("/f/v.ttf", 0, 600));
    for other in ["", "0", "0\t80", "0\t80\t", "x\t80\t/f/a.ttf"] {
        assert_eq!(face(other), None, "{other:?}");
    }
}

#[test]
fn weights_change_between_opentypes_scale_and_fontconfigs() {
    for (opentype, own) in [
        (100, 0),
        (350, 55),
        (400, 80),
        (550, 140),
        (600, 180),
        (900, 210),
    ] {
        assert_eq!(to_fontconfig(opentype), own, "{opentype}");
        assert_eq!(from_fontconfig(f64::from(own)), opentype, "{own}");
    }
    assert_eq!(to_fontconfig(750), 203, "202.5, rounded");
    assert_eq!(from_fontconfig(215.0), 900, "extra black");
}

/// Run by hand (`--nocapture`), to see what a session on this machine sets a text in: the
/// faces of each family and weight, and how long the worker takes to load and to set the
/// first text of a style.
#[test]
#[ignore = "prints the faces the system's fontconfig chooses, to look at"]
fn preview() {
    let text = std::env::var("KOKE_PREVIEW_TEXT")
        .unwrap_or_else(|_| "日本語 ひらがな カタカナ 漢字 English".into());
    let families = [
        FontFamily::SansSerif,
        FontFamily::Serif,
        FontFamily::Monospace,
        FontFamily::Named("Noto Sans CJK JP".into()),
    ];
    let since = |started| MonotonicClock.now().saturating_duration_since(started);
    for locale in ["ja_JP.UTF-8", "en_US.UTF-8", "zh_CN.UTF-8"] {
        let library = FontLibrary::matched(Arc::new(Fontconfig), locale);
        let started = MonotonicClock.now();
        let mut typesetter = Typesetter::load(&library, TypesetterLimits::default());
        let (faces, took) = (typesetter.faces(), since(started));
        println!("{locale}: {faces} faces in {took:.1?}");
        for family in &families {
            for weight in [300, 400, 500, 600, 700, 800] {
                let style = TextStyle::new(family.clone(), 13.0, weight, Overflow::Ellipsis);
                let started = MonotonicClock.now();
                let shape = typesetter.shape(&text, &style, f32::INFINITY);
                let took = since(started);
                let spans = typesetter
                    .face_spans(shape.id)
                    .expect("the shape is cached");
                let faces: Vec<String> = (spans.into_iter())
                    .map(|span| format!("{}={}", &text[span.bytes], span.face))
                    .collect();
                println!("  {family:?} {weight} ({took:.1?}): {}", faces.join(" | "));
            }
        }
    }
}
