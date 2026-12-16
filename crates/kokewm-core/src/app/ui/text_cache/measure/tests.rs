// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m7-plan C16-3): the layout worker's copy of the main loop's learned measures, fed
//! each poll's numbered diff in order, measures a layout as the main loop does and lists
//! the same estimated runs (the inexact table), however the notes interleave with the polls;
//! a note out of order is refused, an old one passed over.

use std::collections::VecDeque;
use std::time::Duration;

use koke_text::{Bound, FontEpoch, TextRequest, TextWorker, WorkerLimits};
use koke_ui::{
    Combination, Content, Decoration, FontFamily, GenericFamily, Layout, LayoutInput, Node,
    PointerState, Selection, Style, Text, Tree, WindowFacts, WindowSize, layout,
};

use super::{LayoutMeasure, MeasureCopy, MeasureEpoch, MeasureFeed, MissedNote, ShapeMeasures};
use crate::app::ui::text_cache::testing::library;

/// A tree of texts in several styles: literal, the title, the app id, CJK.
fn tree() -> Tree {
    let text = |id, text, style| Node::new(id, Content::Text(text)).with_style(style);
    let bold = Style {
        font_weight: Some(700),
        font_size: Some(14.0),
        ..Style::default()
    };
    let mono = Style {
        font_family: Some(FontFamily::Generic(GenericFamily::Monospace)),
        ..Style::default()
    };
    let root = Node::boxed(
        1,
        vec![
            text(3, Text::Literal("kokeWM".into()), Style::default()),
            text(4, Text::WindowTitle, bold.clone()),
            text(5, Text::WindowAppId, mono),
            text(6, Text::Literal("タイトル".into()), bold),
            Node::new(2, Content::ClientArea),
        ],
    );
    Tree::new(Decoration {
        root,
        ..Decoration::default()
    })
    .expect("a valid tree")
}

/// `tree` laid out with `shapes`'s measures, and the runs it estimated.
fn laid(tree: &Tree, shapes: &dyn ShapeMeasures) -> (Layout, Vec<TextRequest>) {
    let selection = Selection::new(tree, Combination(0), &PointerState::default());
    let facts = WindowFacts {
        title: "a window's title",
        app_id: "org.example.app",
        ..WindowFacts::default()
    };
    let measure = LayoutMeasure::new(shapes);
    let size = WindowSize {
        width: 600,
        height: 300,
    };
    let input = LayoutInput::new(tree, &selection, &facts, size, &measure);
    (layout(&input), measure.into_inexact())
}

fn assert_alike(tree: &Tree, worker: &TextWorker, copy: &MeasureCopy, what: &str) {
    let (main_layout, main_inexact) = laid(tree, worker);
    let (copy_layout, copy_inexact) = laid(tree, copy);
    assert_eq!(copy_layout, main_layout, "{what}: the layout");
    assert_eq!(copy_inexact, main_inexact, "{what}: the estimated runs");
}

/// A worker that hands out one result a poll.
fn one_at_a_time() -> TextWorker {
    let limits = WorkerLimits {
        take: Bound {
            count: 1,
            bytes: usize::MAX,
        },
        ..WorkerLimits::default()
    };
    TextWorker::spawn(library(), limits).expect("a worker")
}

#[test]
fn the_copy_lays_out_and_lists_as_the_main_loop_however_its_notes_interleave() {
    let tree = tree();
    let mut worker = one_at_a_time();
    let mut feed = MeasureFeed::default();
    let mut copy = feed.start(worker.learned_measures());
    let mut pending: VecDeque<_> = VecDeque::new();
    assert_alike(&tree, &worker, &copy, "before any shape");
    // Each estimated run is asked for once an epoch (as the text service does): asking again
    // every round would replace the request before its result is taken.
    let mut asked: Vec<TextRequest> = Vec::new();
    let mut next_run = 0;
    let mut reloaded_from: Option<FontEpoch> = None;
    let mut caught_up = 0;
    for round in 0..20_000usize {
        let (_, estimated) = laid(&tree, &worker);
        for request in estimated {
            if !asked.contains(&request) {
                asked.push(request.clone());
                let slot = koke_text::SlotKey {
                    owner: 1,
                    run: next_run,
                };
                next_run += 1;
                worker.request(slot, request);
            }
        }
        let polled = worker.poll();
        pending.extend(feed.note(worker.last_learned()));
        // The worker takes its notes at times of its own: none, one, or all waiting.
        let take = match round % 3 {
            0 => 0,
            1 => 1,
            _ => pending.len(),
        };
        for note in pending.drain(..take.min(pending.len())) {
            copy.apply(note).expect("in order");
        }
        if pending.is_empty() {
            assert_eq!(copy.epoch(), feed.epoch());
            assert_alike(&tree, &worker, &copy, &format!("round {round}"));
            caught_up += 1;
        } else {
            assert!(
                copy.epoch() < feed.epoch(),
                "round {round}: it knows it is behind"
            );
        }
        let exact = laid(&tree, &worker).1.is_empty();
        if exact && pending.is_empty() && polled.results.is_empty() {
            match reloaded_from {
                None => {
                    reloaded_from = Some(worker.font_epoch());
                    worker.reload_fonts();
                    asked.clear();
                }
                Some(before) if worker.font_epoch() > before => break,
                Some(_) => {}
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        reloaded_from.is_some_and(|before| worker.font_epoch() > before),
        "the fonts were loaded again and measured anew"
    );
    assert!(
        laid(&tree, &copy).1.is_empty(),
        "the copy measures every run exactly"
    );
    assert!(caught_up > 3, "{caught_up}");
}

#[test]
fn a_poll_that_learned_nothing_is_no_note() {
    let worker = one_at_a_time();
    let mut feed = MeasureFeed::default();
    assert!(feed.note(worker.last_learned()).is_none());
    assert_eq!(feed.epoch(), MeasureEpoch::default());
}

/// Asks for `text`'s shape and polls until its note comes.
fn next_note(worker: &mut TextWorker, feed: &mut MeasureFeed, text: &str) -> super::MeasureNote {
    let style = super::run_style(
        &FontFamily::default(),
        20.0,
        400,
        koke_ui::Overflow::Ellipsis,
    );
    let request = TextRequest {
        text: text.into(),
        style,
        max_width: f32::INFINITY,
        raster: None,
    };
    worker.request(koke_text::SlotKey { owner: 1, run: 0 }, request);
    for _ in 0..10_000 {
        worker.poll();
        if let Some(note) = feed.note(worker.last_learned()) {
            return note;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the worker did not answer");
}

#[test]
fn a_note_out_of_order_is_refused_and_an_old_one_passed_over() {
    let mut worker = one_at_a_time();
    let mut feed = MeasureFeed::default();
    let mut early = feed.start(worker.learned_measures());
    let first = next_note(&mut worker, &mut feed, "one");
    // A copy started now holds the first note already.
    let mut late = feed.start(worker.learned_measures());
    assert_eq!(late.epoch(), first.epoch());
    let second = next_note(&mut worker, &mut feed, "two");

    assert_eq!(
        early.apply(second.clone()),
        Err(MissedNote {
            applied: MeasureEpoch::default(),
            got: second.epoch(),
        })
    );
    assert_eq!(early.epoch(), MeasureEpoch::default(), "nothing applied");
    early.apply(first.clone()).expect("the next");
    early
        .apply(first.clone())
        .expect("an old one is passed over");
    early.apply(second.clone()).expect("the next");
    assert_eq!(early.epoch(), feed.epoch());

    late.apply(first).expect("passed over");
    late.apply(second).expect("the next");
    assert_eq!(late.epoch(), feed.epoch());
    let tree = tree();
    assert_alike(&tree, &worker, &early, "the early copy");
    assert_alike(&tree, &worker, &late, "the late copy");
}

/// Asks for `text`'s shape and polls, noting nothing, until a poll learns it.
fn learned_unnoted(worker: &mut TextWorker, text: &str) {
    let style = super::run_style(
        &FontFamily::default(),
        20.0,
        400,
        koke_ui::Overflow::Ellipsis,
    );
    let request = TextRequest {
        text: text.into(),
        style,
        max_width: f32::INFINITY,
        raster: None,
    };
    worker.request(koke_text::SlotKey { owner: 2, run: 0 }, request);
    for _ in 0..10_000 {
        worker.poll();
        if !worker.last_learned().is_empty() {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the worker did not answer");
}

/// A poll whose learning never became a note (a second poll in a loop, say) leaves a hole the
/// copy cannot fill: the next note is refused, not applied as if the copy held the hole.
#[test]
fn a_poll_never_noted_makes_the_next_note_a_missed_one() {
    let mut worker = one_at_a_time();
    let mut feed = MeasureFeed::default();
    let mut copy = feed.start(worker.learned_measures());
    let first = next_note(&mut worker, &mut feed, "one");
    copy.apply(first).expect("the next");
    learned_unnoted(&mut worker, "never noted");
    let after = next_note(&mut worker, &mut feed, "three");
    let applied = copy.epoch();
    assert_eq!(
        copy.apply(after.clone()),
        Err(MissedNote {
            applied,
            got: after.epoch(),
        })
    );
}

/// A copy started after a poll and before that poll's note holds what the poll learned: it
/// passes the note over instead of learning it twice (which would forget other runs than
/// the main loop's at the bound of the table).
#[test]
fn a_copy_started_between_a_poll_and_its_note_holds_the_note_already() {
    let mut worker = one_at_a_time();
    let mut feed = MeasureFeed::default();
    let first = next_note(&mut worker, &mut feed, "one");
    let mut early = feed.start(worker.learned_measures());
    assert_eq!(early.epoch(), first.epoch());
    learned_unnoted(&mut worker, "two");
    let mut copy = feed.start(worker.learned_measures());
    let note = feed
        .note(worker.last_learned())
        .expect("the poll learned a run");
    assert_eq!(
        copy.epoch(),
        note.epoch(),
        "the copy holds the poll's learning"
    );
    copy.apply(note.clone()).expect("passed over");
    early.apply(note).expect("the next");
    assert_eq!(copy.epoch(), early.epoch());
    let tree = tree();
    assert_alike(&tree, &worker, &copy, "the copy started between");
    assert_alike(&tree, &worker, &early, "the copy started before");
}

/// m7-plan C16-4: the layout worker's measures take the notes in order; one past a note it
/// missed makes it tell the miss (with its restarts so far) and pass over every later note,
/// until a restart replaces its copy; it then follows the notes after the restart's copy.
#[test]
fn the_worker_s_measures_tell_a_missed_note_until_a_restart() {
    use super::{CopyNote, WorkerMeasures};
    let mut worker = one_at_a_time();
    let mut feed = MeasureFeed::default();
    let mut held = WorkerMeasures::new(feed.start(worker.learned_measures()));
    let first = next_note(&mut worker, &mut feed, "one");
    let second = next_note(&mut worker, &mut feed, "two");
    held.take(CopyNote::Learned(second.clone()));
    let (missed, restarts) = held.missed().expect("the first note missed");
    assert_eq!(missed.got, second.epoch());
    assert_eq!(restarts, 0);
    held.take(CopyNote::Learned(first));
    held.take(CopyNote::Learned(second));
    assert!(held.missed().is_some(), "passed over until restarted");
    assert_eq!(held.copy().epoch(), MeasureEpoch::default());

    held.take(CopyNote::Restart(feed.start(worker.learned_measures())));
    assert!(held.missed().is_none());
    assert_eq!(held.copy().epoch(), feed.epoch());
    let third = next_note(&mut worker, &mut feed, "three");
    held.take(CopyNote::Learned(third));
    assert!(held.missed().is_none());
    assert_eq!(held.copy().epoch(), feed.epoch());
    assert_alike(&tree(), &worker, held.copy(), "after the restart");
    let fourth = next_note(&mut worker, &mut feed, "four");
    let fifth = next_note(&mut worker, &mut feed, "five");
    drop(fourth);
    held.take(CopyNote::Learned(fifth));
    assert_eq!(
        held.missed().map(|(_, r)| r),
        Some(1),
        "a miss after one restart"
    );
}
