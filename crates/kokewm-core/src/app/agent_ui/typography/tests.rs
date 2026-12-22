// SPDX-License-Identifier: GPL-3.0-or-later
//! The real worker on the bundled test fonts (ASCII, `端末直骨`), or on none.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use super::*;

const LEFT: Reader = Reader::Controls(OutputId(1));
const RIGHT: Reader = Reader::Controls(OutputId(2));

fn typography() -> Typography {
    let mut t = Typography::default();
    t.set_fonts(session_fonts_in("ja_JP.UTF-8", Families::default(), None));
    t
}

fn line(native: &str, ascii: &str, room: f64, fit: Fit) -> TextLine {
    TextLine {
        phrase: Phrase::fixed(native, ascii),
        role: Role::Body,
        room,
        fit,
    }
}

fn set(lines: Vec<TextLine>) -> TextSet {
    set_at(120, lines)
}

fn set_at(scale: u32, lines: Vec<TextLine>) -> TextSet {
    TextSet {
        scale: Scale120::from_wire(scale).unwrap(),
        lines,
    }
}

/// Polls until something is to be drawn otherwise.
fn wait(t: &mut Typography) {
    until(t, Typography::poll);
}

fn until(t: &mut Typography, mut done: impl FnMut(&mut Typography) -> bool) {
    for _ in 0..20_000 {
        if done(t) {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the worker did not answer: {t:?}");
}

/// `set` once nothing of it is being made.
fn settled(t: &mut Typography, id: Reader, set: &TextSet) -> Typeset {
    loop {
        match t.typeset(id, set) {
            Typeset::Bitmap(BitmapReason::Loading) => wait(t),
            typeset => return typeset,
        }
    }
}

fn fonts(typeset: Typeset) -> Vec<Rc<SetLine>> {
    match typeset {
        Typeset::Fonts(lines) => lines,
        Typeset::Bitmap(reason) => panic!("{reason:?}"),
    }
}

fn reason(typeset: Typeset) -> BitmapReason {
    match typeset {
        Typeset::Bitmap(reason) => reason,
        Typeset::Fonts(_) => panic!("in fonts"),
    }
}

#[test]
fn nothing_runs_until_a_text_is_asked_for() {
    let mut t = typography();
    assert!(!t.poll());
    t.retain(|_| false);
    assert!(t.worker.is_none());
    t.prewarm();
    assert!(t.worker.is_some());
}

#[test]
fn a_set_is_bitmap_until_all_its_lines_are_there_and_one_poll_tells() {
    let mut t = typography();
    let s = set(vec![
        line("端末", "Terminal", 200., Fit::Whole),
        line("Deny", "Deny", 200., Fit::Whole),
    ]);
    assert_eq!(reason(t.typeset(LEFT, &s)), BitmapReason::Loading);
    wait(&mut t);
    let lines = fonts(t.typeset(LEFT, &s));
    assert_eq!(lines.len(), 2);
    assert!(lines[0].width > 20.);
    assert!(lines[0].texture.raster().pixels().iter().any(|&b| b != 0));
    assert!(!t.poll(), "nothing new");
    let again = fonts(t.typeset(LEFT, &s));
    assert!(Rc::ptr_eq(&lines[0], &again[0]), "the same texture");
}

#[test]
fn a_prewarmed_worker_settles_the_first_set_without_a_font_load() {
    let mut t = typography();
    t.prewarm();
    until(&mut t, |t| {
        t.poll();
        t.loaded
    });
    assert!(!t.settling());
    let s = set(vec![line("a", "a", 90., Fit::Whole)]);
    t.typeset(LEFT, &s);
    assert!(t.settling());
    wait(&mut t);
    assert!(!t.settling());
    fonts(t.typeset(LEFT, &s));
}

#[test]
fn a_line_to_be_read_whole_refuses_the_set_when_cut() {
    let mut t = typography();
    let name = "org.example.a-very-long-application-name";
    let cut = |fit| set(vec![line(name, name, 60., fit)]);
    let typeset = settled(&mut t, LEFT, &cut(Fit::Whole));
    assert_eq!(reason(typeset), BitmapReason::Overflow);
    let lines = fonts(settled(&mut t, LEFT, &cut(Fit::Ellipsis)));
    assert!(lines[0].width <= 60.);
}

#[test]
fn a_missing_character_refuses_a_whole_line_and_only_replaces_a_name() {
    let mut t = typography();
    let whole = set(vec![line("許可", "Allow", 200., Fit::Whole)]);
    let typeset = settled(&mut t, LEFT, &whole);
    assert_eq!(reason(typeset), BitmapReason::MissingGlyph);

    let mixed = |name| {
        set(vec![
            TextLine {
                phrase: name,
                role: Role::Body,
                room: 200.,
                fit: Fit::Ellipsis,
            },
            line("端末", "Terminal", 200., Fit::Whole),
        ])
    };
    let odd = fonts(settled(&mut t, LEFT, &mixed(Phrase::outside("許 agent"))));
    let plain = fonts(settled(&mut t, RIGHT, &mixed(Phrase::outside("? agent"))));
    assert_eq!(
        odd[0].texture.raster().pixels(),
        plain[0].texture.raster().pixels()
    );

    let neither = mixed(Phrase::fixed("許", "可"));
    let typeset = settled(&mut t, LEFT, &neither);
    assert_eq!(reason(typeset), BitmapReason::MissingGlyph);
}

#[test]
fn without_fonts_the_set_stays_in_the_bitmap_font_until_some_come() {
    let mut t = Typography::default();
    t.set_fonts(FontLibrary::from_dirs([], "en_US.UTF-8"));
    let s = set(vec![line("Deny", "Deny", 200., Fit::Whole)]);
    let typeset = settled(&mut t, LEFT, &s);
    assert_eq!(reason(typeset), BitmapReason::NoFonts);
    t.set_fonts(session_fonts_in("en_US.UTF-8", Families::default(), None));
    fonts(settled(&mut t, LEFT, &s));
}

#[test]
fn a_scale_and_new_fonts_make_the_lines_again() {
    let mut t = typography();
    let at = |scale| set_at(scale, vec![line("kokeWM", "kokeWM", 200., Fit::Whole)]);
    let one = fonts(settled(&mut t, LEFT, &at(120)));
    for (scale, factor) in [(150, 1.25), (180, 1.5), (240, 2.)] {
        let lines = fonts(settled(&mut t, LEFT, &at(scale)));
        assert_eq!(lines[0].width, one[0].width, "logical");
        let (w, h) = lines[0].texture.raster().size_px();
        assert!((f64::from(w) - lines[0].width * factor).abs() <= 1.);
        assert!((f64::from(h) - lines[0].height * factor).abs() <= 1.);
    }
    let before = fonts(settled(&mut t, LEFT, &at(120)));
    t.set_fonts(session_fonts_in("ja_JP.UTF-8", Families::default(), None));
    wait(&mut t);
    let after = fonts(settled(&mut t, LEFT, &at(120)));
    assert!(!Rc::ptr_eq(&before[0], &after[0]));
}

#[test]
fn lines_are_shared_by_outputs_and_go_with_the_last_one() {
    let mut t = typography();
    let s = set(vec![line("Deny", "Deny", 200., Fit::Whole)]);
    let left = fonts(settled(&mut t, LEFT, &s));
    let right = fonts(t.typeset(RIGHT, &s));
    assert!(Rc::ptr_eq(&left[0], &right[0]));
    t.retain(|id| id == RIGHT);
    assert_eq!(t.lines.len(), 1);
    t.retain(|_| false);
    assert!(t.lines.is_empty());
    let weak = Rc::downgrade(&left[0]);
    drop((left, right));
    assert!(weak.upgrade().is_none());
}

/// So that one whose upload fails takes nothing of the controls with it.
#[test]
fn a_pointers_name_shares_no_texture_with_the_controls_and_holds_up_no_panel() {
    let mut t = typography();
    let s = set(vec![line("Claude", "Claude", 200., Fit::Ellipsis)]);
    let controls = fonts(settled(&mut t, LEFT, &s));
    let pointer = |grant| Reader::Pointer(OutputId(1), grant);
    assert_eq!(reason(t.typeset(pointer(5), &s)), BitmapReason::Loading);
    assert!(!t.settling(), "only the panels wait for texts");
    wait(&mut t);
    let name = fonts(t.typeset(pointer(5), &s));
    assert!(!Rc::ptr_eq(&name[0], &controls[0]));
    let raster = |line: &Rc<SetLine>| line.texture.raster().clone();
    assert!(!Arc::ptr_eq(&raster(&name[0]), &raster(&controls[0])));
    let same = fonts(t.typeset(pointer(6), &s));
    assert!(Rc::ptr_eq(&name[0], &same[0]), "pointers of one name do");

    t.retain(|r| r != pointer(5));
    assert_eq!(t.lines.len(), 2);
    t.retain(|r| r == LEFT);
    assert_eq!(t.lines.len(), 1);
}

#[test]
fn a_replaced_sets_late_answers_change_nothing() {
    let mut t = typography();
    let old = set(vec![line("old", "old", 200., Fit::Whole)]);
    let new = set(vec![line("new", "new", 200., Fit::Whole)]);
    t.typeset(LEFT, &old);
    fonts(settled(&mut t, LEFT, &new));
    assert_eq!(t.lines.len(), 1);
    assert!(!t.poll());
}

#[test]
fn the_worker_wakes_the_loop() {
    let woken = Arc::new(AtomicUsize::new(0));
    let mut t = typography();
    let count = woken.clone();
    t.set_wake(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    settled(&mut t, LEFT, &set(vec![line("a", "a", 90., Fit::Whole)]));
    assert!(woken.load(Ordering::SeqCst) >= 1);
}

/// A service whose worker ends (its wake panics) at its next answer once the flag is set.
fn mortal() -> (Typography, Arc<AtomicBool>) {
    let doomed = Arc::new(AtomicBool::new(false));
    let mut t = typography();
    let flag = doomed.clone();
    t.set_wake(Arc::new(move || {
        assert!(!flag.swap(false, Ordering::SeqCst), "the test ends it");
    }));
    (t, doomed)
}

/// Both outputs in fonts, then the worker ended by one more line, which nothing took yet.
fn both_shown_then_ended() -> (Typography, TextSet) {
    let (mut t, doomed) = mortal();
    let s = set(vec![line("Deny", "Deny", 200., Fit::Whole)]);
    fonts(settled(&mut t, LEFT, &s));
    fonts(settled(&mut t, RIGHT, &s));
    doomed.store(true, Ordering::SeqCst);
    let last = set(vec![line("last", "last", 200., Fit::Whole)]);
    t.typeset(Reader::Controls(OutputId(3)), &last);
    until(&mut t, |t| !t.worker.as_ref().unwrap().is_alive());
    (t, s)
}

#[test]
fn a_poll_tells_that_the_worker_ended_whoever_noticed_first() {
    let (mut t, s) = both_shown_then_ended();
    assert!(t.poll(), "noticed by the poll");
    assert_eq!(reason(t.typeset(LEFT, &s)), BitmapReason::WorkerGone);
    assert!(!t.poll(), "told once");

    let (mut t, s) = both_shown_then_ended();
    let woken = Arc::new(AtomicUsize::new(0));
    let count = woken.clone();
    t.set_wake(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(reason(t.typeset(LEFT, &s)), BitmapReason::WorkerGone);
    assert_eq!(
        woken.load(Ordering::SeqCst),
        1,
        "the loop comes round again"
    );
    assert!(t.poll(), "the other output changed too");
    assert!(!t.poll(), "told once");
    assert_eq!(reason(t.typeset(RIGHT, &s)), BitmapReason::WorkerGone);
    assert_eq!(woken.load(Ordering::SeqCst), 1);
}

#[test]
fn a_line_the_worker_dropped_is_not_asked_for_again() {
    let mut t = typography();
    let many = (0..limits().requests.count + 50)
        .map(|n| line(&n.to_string(), "n", 90., Fit::Whole))
        .collect();
    let s = set(many);
    t.typeset(LEFT, &s);
    let asked = t.next_run;
    let typeset = settled(&mut t, LEFT, &s);
    assert_eq!(reason(typeset), BitmapReason::MissingGlyph);
    until(&mut t, |t| {
        t.poll();
        !t.lines.values().any(|l| matches!(l, Line::Asked(_)))
    });
    assert_eq!(t.next_run, asked);
}

#[test]
fn an_empty_name_is_set_as_nothing() {
    let mut t = typography();
    let name = Phrase::outside("\u{FE0F}");
    assert_eq!(name.native, "");
    let s = set(vec![TextLine {
        phrase: name,
        role: Role::Body,
        room: 90.,
        fit: Fit::Ellipsis,
    }]);
    let lines = fonts(settled(&mut t, LEFT, &s));
    assert_eq!(lines[0].width, 0.);
    assert!(lines[0].texture.raster().pixels().iter().all(|&b| b == 0));
}

#[test]
fn an_outside_name_is_cut_where_no_line_could_show_more() {
    let full = Phrase::outside(&"a".repeat(256));
    assert_eq!(full.native, "a".repeat(256));
    let long = Phrase::outside(&"端".repeat(100_000));
    assert_eq!(long.native, "端".repeat(256) + "…");
    assert_eq!(long.ascii, "?".repeat(256) + "...");
}

#[test]
fn outside_names_cannot_hide_or_reorder_text() {
    let name = Phrase::outside("a\u{202E}b\u{200B}c\nd\u{7}e\u{FE0F}端");
    assert_eq!(name.native, "a?b?c d?e端");
    assert_eq!(name.ascii, "a?b?c d?e?");
}

#[test]
fn the_language_is_the_messages_and_han_forms_follow_it() {
    let env = |vars: &'static [(&str, &str)]| {
        move |name: &str| {
            (vars.iter().find(|(n, _)| *n == name)).map(|(_, value)| (*value).to_owned())
        }
    };
    let japanese = env(&[("LC_CTYPE", "zh_CN.UTF-8"), ("LC_MESSAGES", "ja_JP.UTF-8")]);
    assert_eq!(messages_locale(japanese), "ja_JP.UTF-8");
    assert_eq!(fonts_locale(japanese), "ja_JP.UTF-8");
    let english = env(&[("LC_MESSAGES", "en_US.UTF-8"), ("LANG", "ja_JP.UTF-8")]);
    assert_eq!(messages_locale(english), "en_US.UTF-8");
    assert_eq!(
        fonts_locale(english),
        "ja_JP.UTF-8",
        "names keep their forms"
    );
    let all = env(&[("LC_ALL", "C"), ("LC_MESSAGES", "ja_JP.UTF-8")]);
    assert_eq!(messages_locale(all), "C");
    assert_eq!(messages_locale(env(&[])), "en_US.UTF-8");
}
