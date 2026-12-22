// SPDX-License-Identifier: GPL-3.0-or-later

use koke_geom::Scale120;

use super::*;
use crate::app::agent::{Access, Cue, SeatMode};
use crate::app::agent_ui::samples::{Sample, samples};

fn scales() -> impl Iterator<Item = Scale120> {
    [120, 150, 180, 240]
        .into_iter()
        .map(|n| Scale120::from_wire(n).unwrap())
}

fn sample(name: &str, language: Language) -> Sample {
    (samples(Scale120::ONE).into_iter())
        .find(|s| s.name.ends_with(&format!("-{name}")) && s.language == language)
        .unwrap()
}

fn rich(sample: &Sample) -> Rich {
    Rich::new(&sample.view, sample.language)
        .unwrap_or_else(|| panic!("{} does not fit", sample.name))
}

fn middle(rect: Area) -> Location {
    Location::new(
        (rect.left() + rect.right()) / 2.,
        (rect.top() + rect.bottom()) / 2.,
    )
}

fn said(rich: &Rich) -> Vec<&str> {
    let lines = rich.set.lines.iter();
    lines.map(|line| line.phrase.native.as_str()).collect()
}

/// Where the lines along and beside every edge of the cards and buttons cross: their edges,
/// their corners and the gaps between them.
fn around_every_edge(rich: &Rich) -> Vec<Location> {
    let cards = rich.surfaces.iter().flat_map(|s| s.cards.iter().copied());
    let areas: Vec<Area> = cards.chain(rich.buttons().map(|(_, rect)| rect)).collect();
    let beside = |edge: f64| [-7., -1., -0.25, 0., 0.25, 1., 7.].map(|by| edge + by);
    let lines = |edges: &dyn Fn(&Area) -> [f64; 2]| -> Vec<f64> {
        let mut lines: Vec<_> = areas.iter().flat_map(edges).flat_map(beside).collect();
        lines.sort_by(f64::total_cmp);
        lines.dedup();
        lines
    };
    let xs = lines(&|r| [r.left(), r.right()]);
    let ys = lines(&|r| [r.top(), r.bottom()]);
    (xs.iter())
        .flat_map(|&x| ys.iter().map(move |&y| Location::new(x, y)))
        .collect()
}

#[test]
fn every_state_fits_and_each_button_is_hit_where_it_is() {
    for scale in scales() {
        for sample in samples(scale) {
            let rich = rich(&sample);
            let output = sample.view.frame.logical_rect().to_f64();
            for (decision, rect) in rich.buttons() {
                let name = &sample.name;
                assert!(output.contains_point(rect.origin()), "{name}");
                assert_eq!(rich.decision(middle(rect)), Some(decision), "{name}");
                assert!(rich.contains(middle(rect)));
                let beside = Location::new(rect.left() - 2., middle(rect).y());
                assert_ne!(rich.decision(beside), Some(decision), "{name}");
            }
            let card = rich.surfaces[0].cards[0];
            assert_eq!(rich.decision(card.origin()), None);
            // The tree fills the room under the cards; only the cards take the pointer.
            assert!(!rich.contains(Location::new(2., output.bottom() - 2.)));
            assert!(card.right() <= output.right() - CORNER);
        }
    }
}

#[test]
fn a_prompt_has_one_deny_and_one_allow_and_every_grant_a_way_back() {
    for sample in samples(Scale120::ONE) {
        let rich = rich(&sample);
        let panel = &sample.view.panel;
        let count = |d| {
            rich.buttons()
                .filter(|(decision, _)| *decision == d)
                .count()
        };
        let asked = usize::from(panel.pending.is_some());
        assert_eq!(count(Decision::Allow), asked);
        assert_eq!(count(Decision::Deny), asked);
        for grant in &panel.active {
            let back = count(Decision::Take(grant.id)) + count(Decision::TakeAll);
            assert!(back >= 1, "{}", sample.name);
        }
    }
}

#[test]
fn the_pointer_the_time_and_arming_change_neither_the_hits_nor_the_texts() {
    let mut sample = sample("conflict", Language::Japanese);
    let before = rich(&sample);
    let boxes = |rich: &Rich| rich.buttons().collect::<Vec<_>>();
    let points = around_every_edge(&before);
    let hits = |rich: &Rich| -> Vec<_> {
        let hit = |at: &Location| (rich.contains(*at), rich.decision(*at));
        points.iter().map(hit).collect()
    };
    let expected = hits(&before);
    for (decision, _) in before.buttons() {
        assert!(expected.contains(&(true, Some(decision))));
    }
    sample.view.panel.armed = false;
    for left in sample.view.panel.left.values_mut() {
        left.secs = 3;
    }
    let mut cues = vec![None];
    for (decision, _) in before.buttons() {
        for pressed in [false, true] {
            cues.push(Some(Cue { decision, pressed }));
        }
    }
    for cue in cues {
        sample.view.cue = cue;
        let after = rich(&sample);
        assert_eq!(boxes(&after), boxes(&before));
        // Not the tables themselves: the bar's filled part is a node, without a role.
        let same = hits(&after) == expected;
        assert!(same, "{cue:?} changes what is hit");
        assert_eq!(after.set, before.set);
    }
}

#[test]
fn a_covered_window_keeps_the_texts_but_has_no_badge() {
    let mut sample = sample("badge", Language::English);
    let shown = rich(&sample);
    assert_eq!(shown.surfaces.len(), 2);
    let badge = shown.surfaces[1].cards[0];
    let (&id, (_, rect)) = sample.view.windows.iter().next().unwrap();
    let rect = rect.unwrap();
    sample.view.occluders.insert(id, vec![rect]);
    let covered = rich(&sample);
    assert_eq!(covered.surfaces.len(), 1);
    assert_eq!(covered.set, shown.set);
    assert!(!covered.contains(middle(badge)));
    // Nor where the cards at the top are.
    sample.view.occluders.clear();
    let card = shown.surfaces[0].cards[0];
    let under = Area::from_edges(card.left(), 0., card.right(), 400.).unwrap();
    sample.view.windows.get_mut(&id).unwrap().1 = Some(under);
    assert_eq!(rich(&sample).surfaces.len(), 1);
}

#[test]
fn the_whole_identity_is_shown_and_never_cut() {
    let sample = sample("control-long-name", Language::Japanese);
    let request = sample.view.panel.pending.clone().unwrap();
    let rich = rich(&sample);
    let whole: String = (rich.set.lines.iter())
        .filter(|l| l.fit == Fit::Whole && l.role == Role::Caption)
        .map(|l| l.phrase.native.as_str())
        .collect();
    let identity = identity(&sample.view, request.scope);
    let Scope::Window(id) = request.scope else {
        panic!("a window's request");
    };
    assert!(identity.ends_with(&sample.view.windows[&id].0));
    assert!(whole.contains(&identity), "{whole}");
    assert!(said(&rich).contains(&request.label.as_str()));
    assert_eq!(dotted("a · b").ascii, "a - b");
}

#[test]
fn no_japanese_text_is_wider_than_its_room() {
    // A full-width character is as wide as the font's size, whatever the weight.
    for sample in samples(Scale120::ONE) {
        for line in &rich(&sample).set.lines {
            let text = &line.phrase.native;
            let wide = text.chars().filter(|c| !c.is_ascii()).count();
            let narrow = text.chars().count() - wide;
            let width = (wide as f64 + 0.6 * narrow as f64) * line.role.size();
            let ours = line.fit == Fit::Whole && wide > 0;
            assert!(!ours || width <= line.room, "{}: {text}", sample.name);
        }
    }
}

#[test]
fn a_narrow_panel_leaves_no_word_alone_on_a_line() {
    let shown = rich(&sample("narrowest", Language::English));
    let said = said(&shown);
    assert!(said.contains(&"It can click, scroll and type in every app."));
    let request = "Agent #7 · PID 41207 · existing seat";
    assert!(said.contains(&request), "{said:?}");
}

#[test]
fn wrapping_keeps_every_character_within_the_room() {
    let text = format!("k1.2 org.example.{}.Editor-日本語", "Wm".repeat(30));
    let lines = wrap(&text, 300., 12.);
    assert_eq!(lines.concat(), text);
    assert!(lines.len() > 1);
    assert!(
        lines
            .iter()
            .all(|l| !l.is_empty() && l.chars().count() < 60)
    );
    assert_eq!(wrap("short", 300., 12.), ["short"]);
    assert_eq!(
        wrap("一二三四、五六七八九", 100., 12.),
        ["一二三四、", "五六七八九"]
    );
}

#[test]
fn control_and_viewing_are_told_apart() {
    let says = |name, language, text: &str| {
        let sample = sample(name, language);
        said(&rich(&sample)).contains(&text)
    };
    let ja = Language::Japanese;
    let en = Language::English;
    assert!(says("control-window", ja, "画面の閲覧は含みません"));
    assert!(says(
        "control-window",
        en,
        "Viewing the screen is not included."
    ));
    assert!(says("control-window", ja, "操作を許可"));
    assert!(says("view-window", ja, "操作は含みません"));
    assert!(says("view-desktop", en, "Control is not included."));
    assert!(says("view-window", en, "Allow viewing"));
    assert!(!says("view-window", en, "Allow control"));
    assert!(says(
        "view-then-control",
        en,
        "It can already view this, and could then do both."
    ));
    assert!(!says("view-then-control", ja, "画面の閲覧は含みません"));
    assert!(says("conflict", ja, "切り替えて許可"));
    assert!(says(
        "conflict",
        ja,
        Language::Japanese.conflict().native.as_str()
    ));
}

#[test]
fn the_seat_is_said_as_it_was_asked_for() {
    let mut sample = sample("control-window", Language::English);
    let own = "It uses a pointer and keyboard of its own.";
    assert!(said(&rich(&sample)).contains(&own));
    sample.view.panel.pending.as_mut().unwrap().access = Access::Input(SeatMode::Existing);
    let shared = rich(&sample);
    assert!(!said(&shared).contains(&own));
    assert!(said(&shared).contains(&"To apps, its input looks like your own."));
}

#[test]
fn another_connections_view_is_not_this_ones() {
    let mut sample = sample("view-then-control", Language::English);
    sample.view.panel.active[0].peer = 99;
    assert!(said(&rich(&sample)).contains(&"Viewing the screen is not included."));
}

#[test]
fn too_small_an_output_has_no_rich_panel() {
    let mut sample = sample("control-window", Language::Japanese);
    for (width, height) in [(400, 900), (1280, 240)] {
        sample.view.frame = OutputFrame::new(
            koke_geom::Point::new(0, 0),
            koke_geom::Size::new(width, height).unwrap(),
            Scale120::ONE,
            koke_geom::Transform::Normal,
        )
        .unwrap();
        assert!(Rich::new(&sample.view, sample.language).is_none());
    }
}

#[test]
fn the_language_is_the_locales() {
    for (locale, language) in [
        ("ja_JP.UTF-8", Language::Japanese),
        ("ja", Language::Japanese),
        ("en_US.UTF-8", Language::English),
        ("C", Language::English),
        ("jam_JM", Language::English),
        ("", Language::English),
    ] {
        assert_eq!(Language::of(locale), language, "{locale}");
    }
}

#[test]
fn glyphs_come_back_from_their_keys_and_no_other_image_is_drawn() {
    for glyph in [Glyph::Pointer, Glyph::Eye, Glyph::Display, Glyph::Window] {
        let key = glyph.key(theme::VIEW);
        assert_eq!(Glyph::of_key(&key), Some((glyph, theme::VIEW)));
    }
    assert_eq!(Glyph::of_key(b"icon.png"), None);
    assert_eq!(Glyph::of_key(&[]), None);
}
