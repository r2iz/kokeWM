// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m7-plan C16-5, CX1-10): the worker's results prepared over the revision a window shows
//! when they are asked for, through `UiWindows` and the playback as the app publishes them
//! (`drive`'s `decoration_published`): a result prepared over a revision the other lane
//! replaced is dropped and asked for again (never a FLIP from A to C after B), the hover held
//! across a configure while such a result is on its way, and a result that estimated runs at an
//! older epoch of the measures laid out again; the runs a dropped result estimated are asked for
//! all the same.

use std::collections::BTreeMap;

use koke_ui::{StateAtom, UiPoint, WindowSize};

use super::{App, MAXIMIZED, SIZE, wide};
use crate::app::ui::budget::Holding;
use crate::app::ui::playback::Playback;
use crate::app::ui::revision::UiRevisionId;
use crate::app::ui::test_support::{declare, window};
use crate::app::ui::text_cache::measure::MeasureEpoch;
use crate::app::ui::windows::Ran;
use crate::wm::WindowId;

const ROOM: Holding = Holding {
    nodes: usize::MAX,
    regions: usize::MAX,
};

/// One publication: the revision shown before it, the revision its prepared motion was worked
/// out over (none: not prepared), and whether that was of use.
#[derive(Debug)]
struct Publication {
    before: Option<UiRevisionId>,
    base: Option<Option<UiRevisionId>>,
    of_use: bool,
}

/// The app's loop and its publication: the playback moves from what it shows with what the
/// worker prepared.
struct Published {
    app: App,
    play: Playback,
    shown: BTreeMap<WindowId, UiRevisionId>,
    log: Vec<Publication>,
    /// The runs the loops' results estimated, asked for.
    asked: usize,
}

impl Published {
    fn new() -> Self {
        Self {
            app: App::new(),
            play: Playback::default(),
            shown: BTreeMap::new(),
            log: Vec::new(),
            asked: 0,
        }
    }

    fn run(&mut self) -> Ran {
        let ran = self.app.run();
        let now = self.app.now();
        for id in &ran.published {
            let revision = self.app.ui.revision(*id).cloned();
            let prepared = self.app.ui.take_prepared(*id);
            let base = prepared.as_ref().map(|p| p.base());
            let of_use = self
                .play
                .published_prepared(*id, revision.as_ref(), prepared, now, ROOM);
            let published = revision.as_ref().map(|r| r.id());
            let before = match published {
                Some(r) => self.shown.insert(*id, r),
                None => self.shown.remove(id),
            };
            self.log.push(Publication {
                before,
                base,
                of_use,
            });
        }
        self.asked += self.app.ui.take_estimated().len();
        ran
    }

    /// Every publication the worker prepared moved from the revision shown before it, as
    /// prepared.
    fn assert_each_moved_from_what_it_showed(&self) {
        for p in &self.log {
            if let Some(base) = p.base {
                assert_eq!(base, p.before, "prepared over what it showed: {p:?}");
                assert!(p.of_use, "of use: {p:?}");
            }
        }
    }
}

/// CX1-10: the lanes Now and Configured. A shows; the configured lane's result for a maximize
/// is prepared over A; meanwhile the now lane publishes B (a new title). Once the configure is
/// committed, the result prepared over A is not published (its FLIP would move from A's boxes
/// after B): it is asked for again over B, never built in the loop, and then published,
/// prepared over B. The runs each result estimated are asked for, the dropped ones' too (the
/// bar and its title are drawn maximized too).
#[test]
fn a_result_prepared_over_a_revision_the_other_lane_replaced_is_asked_for_again() {
    let mut p = Published::new();
    p.app.worker.estimating.set(true);
    let mut always = wide(300, 20);
    always.root.children[0].present = None;
    p.app.batch(&[declare(1, 1, Some(always))]);
    p.app.map(1);
    p.run();
    p.app.worker.finish();
    assert_eq!(p.run().published, [window(1)]);
    let a = p.app.id(1).expect("A");
    assert!(p.asked > 0, "the title estimated");

    p.app.configure(1, MAXIMIZED, 5);
    p.run();
    assert_eq!(
        p.app.worker.requests(),
        1,
        "the configured lane asks over A"
    );
    p.app.worker.finish();
    p.app.ui.set_title(window(1), "another title");
    assert_eq!(p.run().published, [], "the maximize waits for its commit");
    p.app.worker.finish();
    assert_eq!(p.run().published, [window(1)], "B, on the now lane");
    let b = p.app.id(1).expect("B");
    assert_ne!(a, b);
    assert_eq!(p.app.top(1), Some(20), "not maximized yet");

    p.app.ui.committed(window(1), 5);
    let ran = p.run();
    assert_eq!(ran.published, [], "prepared over A: not published after B");
    assert_eq!(p.app.ui.rebased(), 1);
    assert_eq!(p.app.id(1), Some(b), "B stays meanwhile");
    assert_eq!(
        p.app.worker.requests(),
        1,
        "asked for again on the worker, not built in the loop"
    );
    p.app.worker.finish();
    let ran = p.run();
    assert_eq!(ran.published, [window(1)], "the maximize, prepared over B");
    assert_eq!(ran.settled.len(), 1, "its configure settled");
    assert_eq!(p.app.top(1), Some(0));
    let last = p.log.last().expect("published");
    assert_eq!(last.before, Some(b));
    assert_eq!(last.base, Some(Some(b)));
    p.assert_each_moved_from_what_it_showed();
    assert_eq!(p.log.len(), 3, "A, B, the maximize: {:?}", p.log);
    assert!(!p.run().busy);
    assert_eq!(
        p.asked,
        p.app.worker.estimated_runs.get(),
        "every result's estimated runs asked for, the dropped ones' too"
    );
}

/// The pointer hovers a large decoration and stays there across a configure whose result,
/// prepared over the hovered revision, is on its way while the now lane publishes another
/// revision: the hover is kept throughout, the result asked for again over the revision shown,
/// and the configure's revision comes hovered.
#[test]
fn hover_held_across_a_configure_while_its_prepared_result_is_in_flight() {
    let mut p = Published::new();
    let mut hovered = wide(300, 20);
    hovered.root.children[0].hover = Some(koke_policy::contract::ui::UiStyle {
        opacity: Some(0.5),
        ..koke_policy::contract::ui::UiStyle::default()
    });
    p.app.batch(&[declare(1, 1, Some(hovered))]);
    p.app.map(1);
    p.run();
    p.app.worker.finish();
    p.run();
    assert!(
        p.app
            .ui
            .pointer_motion(window(1), Some(UiPoint::new(10.0, 10.0).into()))
    );
    p.run();
    p.app.worker.finish();
    assert_eq!(p.run().published, [window(1)], "hovered");
    let hover = |p: &Published| {
        p.app
            .ui
            .pointer_state(window(1))
            .is_some_and(|s| !s.hovered.is_empty())
            && p.app
                .ui
                .atoms_now(window(1))
                .is_some_and(|a| a.contains(StateAtom::Hovered))
    };
    assert!(hover(&p));

    p.app.configure(1, MAXIMIZED, 5);
    p.run();
    p.app.worker.finish();
    assert!(
        !p.app
            .ui
            .pointer_motion(window(1), Some(UiPoint::new(11.0, 10.0).into())),
        "the pointer stays on the same nodes"
    );
    p.app.ui.set_title(window(1), "another title");
    p.run();
    assert!(hover(&p), "kept while the result is on its way");
    p.app.worker.finish();
    assert_eq!(p.run().published, [window(1)], "the new title, hovered");
    assert!(hover(&p));
    p.app.ui.committed(window(1), 5);
    assert_eq!(
        p.run().published,
        [],
        "asked for again over the revision shown"
    );
    assert_eq!(p.app.ui.rebased(), 1);
    assert!(hover(&p), "kept");
    p.app.worker.finish();
    let ran = p.run();
    assert_eq!(ran.published, [window(1)], "the configure's revision");
    assert_eq!(p.app.top(1), Some(0));
    assert!(hover(&p), "with the hover");
    let shown = p.app.ui.revision(window(1)).expect("decorated");
    let pointer = p.app.ui.pointer_state(window(1)).expect("mapped");
    assert!(
        shown.selection().is_of(
            shown.tree(),
            koke_ui::Combination(shown.combination()),
            &pointer
        ),
        "selected with the pointer's nodes"
    );
    p.assert_each_moved_from_what_it_showed();
}

/// The worker's result records the epoch of the measures it measured with: one that estimated
/// runs at an older epoch than the worker's now (shapes came since) is installed and laid out
/// again with the measures now; one at the worker's epoch, or one that estimated nothing, is
/// not.
#[test]
fn a_result_that_estimated_runs_at_an_older_epoch_is_laid_out_again() {
    let mut app = App::new();
    app.worker.estimating.set(true);
    app.worker.epoch.set(Some(MeasureEpoch::of(1)));
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    app.run();
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(
        app.worker.requests(),
        0,
        "measured at the worker's epoch: nothing more"
    );
    assert!(!app.ui.take_estimated().is_empty(), "its runs asked for");

    app.ui.resized(window(1), WindowSize { width: 300, ..SIZE });
    app.run();
    app.worker.finish();
    app.worker.epoch.set(Some(MeasureEpoch::of(2)));
    assert_eq!(app.run().published, [window(1)], "installed");
    assert_eq!(
        app.worker.requests(),
        1,
        "and laid out again, at the newer epoch"
    );
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(app.worker.requests(), 0);

    app.worker.estimating.set(false);
    app.ui.resized(window(1), WindowSize { width: 250, ..SIZE });
    app.run();
    app.worker.finish();
    app.worker.epoch.set(Some(MeasureEpoch::of(3)));
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(app.worker.requests(), 0, "it estimated nothing");
    assert!(!app.run().busy);
}
