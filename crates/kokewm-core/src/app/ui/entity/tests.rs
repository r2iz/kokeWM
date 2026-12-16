// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: `app::ui::entity` (m6-plan 4.12, 3.30, 4.3a): the now lane shows its newest layout,
//! the configured lane waits for its layout and its configure's commit (not an older
//! serial's), a newer configure replaces the one waited for, a timeout ends the wait, and a
//! stale layout (another request, another mapping) is dropped.

use std::time::Duration;

use koke_time::MonoTime;
use koke_ui::Insets;

use super::{EMERGENCY_INSETS, Proposal, Proposed, Shown, UiEntity};
use crate::app::ui::budget::Holding;
use crate::app::ui::layouts::{Lane, LayoutToken};
use crate::app::ui::test_support::{built_of, proposal};

fn t(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

fn top(n: u32) -> Insets {
    Insets {
        top: n,
        ..Insets::default()
    }
}

fn waits(proposed: Proposed) -> LayoutToken {
    match proposed {
        Proposed::Waits(token) => token,
        Proposed::Shown => panic!("a tree waits for its layout"),
    }
}

/// Proposes `p` on `lane` and lays it out at once; the token.
fn lay(entity: &mut UiEntity<u32>, lane: Lane, p: Proposal) -> LayoutToken {
    let layout = built_of(&p);
    let token = waits(entity.propose(lane, p));
    assert!(
        entity.install(token, layout, None).installed(),
        "its lane waits for it"
    );
    token
}

fn shown_top(entity: &UiEntity<u32>) -> Option<u32> {
    entity.current().revision().map(|r| r.insets().top)
}

#[test]
fn the_now_lane_shows_its_newest_layout_and_drops_a_stale_one() {
    let mut entity = UiEntity::<u32>::new(1, top(20));
    let first = proposal(20, 0);
    let first_layout = built_of(&first);
    let old = waits(entity.propose(Lane::Now, first));
    assert!(
        entity.current().revision().is_none(),
        "nothing until it is laid"
    );
    let second = proposal(20, 0);
    let second_layout = built_of(&second);
    let new = waits(entity.propose(Lane::Now, second));
    assert_ne!(old, new);
    assert!(
        !entity.install(old, first_layout, None).installed(),
        "an older request's layout"
    );
    assert!(entity.current().revision().is_none());
    assert!(entity.awaited(new).is_some());
    assert!(entity.install(new, second_layout.clone(), None).installed());
    assert_eq!(shown_top(&entity), Some(20));
    assert!(
        !entity.install(new, second_layout, None).installed(),
        "taken once"
    );
}

#[test]
fn a_built_of_another_mapping_is_dropped() {
    let mut entity = UiEntity::<u32>::new(2, top(20));
    let p = proposal(20, 0);
    let layout = built_of(&p);
    let token = waits(entity.propose(Lane::Now, p));
    let earlier = LayoutToken {
        generation: 1,
        ..token
    };
    assert!(!entity.install(earlier, layout.clone(), None).installed());
    assert!(entity.install(token, layout, None).installed());
}

#[test]
fn the_configured_lane_waits_for_its_layout_and_its_commit() {
    let mut entity = UiEntity::<u32>::new(1, top(20));
    lay(&mut entity, Lane::Now, proposal(20, 0));
    let before = entity.current().revision().map(|r| r.id());

    entity.window_configured(5, top(0), t(100));
    assert!(entity.waits_for_configure());
    assert_eq!(entity.deadline(), Some(t(100)));
    lay(&mut entity, Lane::Configured, proposal(20, 1));
    assert!(!entity.settle(None).published(), "not committed");
    assert_eq!(entity.current().revision().map(|r| r.id()), before);
    assert!(!entity.committed(4), "an older serial's commit");
    assert!(!entity.settle(None).published());
    assert!(entity.committed(5));
    assert_eq!(entity.sized(), top(0));
    assert!(entity.settle(None).published());
    assert_eq!(shown_top(&entity), Some(0));
    assert!(!entity.waits_for_configure());
}

#[test]
fn a_commit_before_the_layout_waits_for_the_layout() {
    let mut entity = UiEntity::<u32>::new(1, top(20));
    lay(&mut entity, Lane::Now, proposal(20, 0));
    entity.window_configured(5, top(0), t(100));
    let p = proposal(20, 1);
    let layout = built_of(&p);
    let token = waits(entity.propose(Lane::Configured, p));
    assert!(entity.committed(6));
    assert!(entity.configure_done());
    assert!(!entity.settle(None).published(), "the layout runs");
    assert_eq!(shown_top(&entity), Some(20));
    assert!(entity.install(token, layout, None).installed());
    assert!(entity.settle(None).published());
    assert_eq!(shown_top(&entity), Some(0));
}

/// Maximize, then restore before the commit (m6-plan 4.12): the restore's configure replaces
/// the maximize's, whose commit publishes nothing.
#[test]
fn a_newer_configure_replaces_the_one_waited_for() {
    let mut entity = UiEntity::<u32>::new(1, top(20));
    lay(&mut entity, Lane::Now, proposal(20, 0));
    entity.window_configured(5, top(0), t(100));
    lay(&mut entity, Lane::Configured, proposal(20, 1));
    entity.window_configured(6, top(20), t(110));
    assert!(!entity.committed(5));
    assert!(
        !entity.settle(None).published(),
        "what the maximize made went"
    );
    lay(&mut entity, Lane::Configured, proposal(20, 0));
    assert!(!entity.settle(None).published());
    assert!(entity.committed(6));
    assert!(entity.settle(None).published());
    assert_eq!(shown_top(&entity), Some(20));
}

#[test]
fn a_timeout_ends_the_wait() {
    let mut entity = UiEntity::<u32>::new(1, top(20));
    entity.window_configured(5, top(0), t(100));
    lay(&mut entity, Lane::Configured, proposal(20, 1));
    assert!(!entity.due(t(99)));
    assert!(entity.due(t(100)));
    assert!(entity.settle(None).published());
    assert_eq!(shown_top(&entity), Some(0));
}

#[test]
fn an_asked_configure_waits_to_be_sent_and_keeps_what_was_made() {
    let mut entity = UiEntity::<u32>::new(1, top(20));
    lay(&mut entity, Lane::Now, proposal(20, 0));
    entity.ask_configure(top(30));
    assert!(entity.configure_unsent());
    lay(&mut entity, Lane::Configured, proposal(30, 0));
    assert!(!entity.committed(100), "nothing sent yet");
    assert!(entity.configure_sent(9, t(100)));
    assert!(!entity.configure_sent(10, t(100)), "sent already");
    assert!(entity.committed(9));
    assert!(
        entity.settle(None).published(),
        "what was made before it was sent"
    );
    assert_eq!(shown_top(&entity), Some(30));
}

#[test]
fn bare_and_emergency_proposals_show_at_once() {
    let mut entity = UiEntity::<u32>::new(1, Insets::default());
    assert!(matches!(
        entity.propose(Lane::Now, Proposal::Emergency),
        Proposed::Shown
    ));
    assert_eq!(entity.current().insets(), EMERGENCY_INSETS);
    entity.window_configured(5, Insets::default(), t(100));
    entity.propose(Lane::Configured, Proposal::Bare);
    assert!(entity.committed(5));
    assert!(entity.settle(None).published());
    assert!(matches!(entity.current(), Shown::Bare));
    assert_eq!(entity.current().insets(), Insets::default());
}

#[test]
fn what_an_entity_holds_counts_every_live_revision() {
    let mut entity = UiEntity::<u32>::new(1, top(20));
    assert_eq!(entity.holding(), Holding::default());
    lay(&mut entity, Lane::Now, proposal(20, 0));
    assert_eq!(
        entity.holding(),
        Holding {
            nodes: 4,
            regions: 4
        }
    );
    entity.window_configured(5, top(0), t(100));
    let maximized = proposal(20, 1);
    assert_eq!(
        entity.holding_with(Some((Lane::Configured, &maximized))),
        Holding {
            nodes: 8,
            regions: 6
        },
        "the bar is not there when maximized"
    );
    waits(entity.propose(Lane::Configured, maximized));
    assert_eq!(entity.holding().nodes, 8);
}

/// CP-M6-3 G2-02: a newer configure drops the layout the older one waited for, so the older
/// request's result is stale (never published with the newer configure's commit).
#[test]
fn a_newer_configure_drops_the_layout_the_older_one_waited_for() {
    let mut entity = UiEntity::<u32>::new(1, top(20));
    lay(&mut entity, Lane::Now, proposal(20, 0));
    entity.window_configured(5, top(0), t(100));
    let old = proposal(20, 1);
    let old_layout = built_of(&old);
    let stale = waits(entity.propose(Lane::Configured, old));
    entity.window_configured(6, top(20), t(110));
    assert!(
        entity.awaited(stale).is_none(),
        "the older request waits no more"
    );
    assert!(
        !entity.install(stale, old_layout, None).installed(),
        "its layout is stale"
    );
    assert!(entity.committed(6));
    assert!(
        !entity.settle(None).published(),
        "nothing made for the newer configure"
    );
    assert_eq!(shown_top(&entity), Some(20));
    assert!(!entity.waits_for_layout(), "no layout waited for");
}

/// m7-plan C16-1: a window that shows nothing while its tree is laid out stands the
/// emergency frame in, its tree still awaited; a configure's tree only once the configure is
/// done, and never in place of a revision.
#[test]
fn the_emergency_frame_stands_in_for_nothing_while_the_tree_is_laid_out() {
    let mut entity = UiEntity::<u32>::new(1, top(20));
    assert!(
        !entity.waits_bare() && !entity.stand_in(),
        "nothing awaited"
    );
    let p = proposal(20, 0);
    let laid = built_of(&p);
    let token = waits(entity.propose(Lane::Now, p));
    assert!(entity.waits_bare());
    assert!(entity.stand_in());
    assert!(matches!(entity.current(), Shown::Emergency));
    assert!(!entity.waits_bare(), "it shows the frame");
    assert!(
        entity.install(token, laid, None).installed(),
        "the tree still awaited"
    );
    assert_eq!(shown_top(&entity), Some(20));
    assert!(!entity.stand_in(), "a revision stays");

    let mut entity = UiEntity::<u32>::new(1, top(0));
    entity.window_configured(5, top(20), t(100));
    let p = proposal(20, 0);
    let laid = built_of(&p);
    let token = waits(entity.propose(Lane::Configured, p));
    assert!(entity.waits_bare());
    assert!(
        !entity.stand_in(),
        "the configure is not done: its states do not hold yet"
    );
    assert!(entity.committed(5));
    assert!(entity.stand_in());
    assert!(matches!(entity.current(), Shown::Emergency));
    assert!(entity.install(token, laid, None).installed());
    assert!(entity.settle(None).published(), "the tree comes later");
    assert_eq!(shown_top(&entity), Some(20));
}

/// L2-3 (AFX verify): a publication's prepared moves that a newer install replaces before the
/// publication took them are let go off the loop (`revision::drop_off_loop`), as a large tree is.
#[test]
fn an_untaken_publication_plan_a_newer_install_replaces_is_let_go_off_the_loop() {
    use crate::app::ui::playback::Prepared;
    let drops = crate::app::ui::revision::DeferredDrops::begin();
    let planned = |p: &Proposal, base: Option<&crate::app::ui::revision::UiSceneRevision>| {
        let Proposal::Laid { tree, .. } = p else {
            panic!("a tree's proposal");
        };
        let mut built = built_of(p);
        built.prepared = Some(Prepared::over(
            base,
            tree.arc(),
            koke_ui::Combination(0),
            &built.built.looks,
            &built.built.layout,
            &built.motion,
        ));
        built
    };
    let mut entity = UiEntity::<u32>::new(1, top(20));
    let first = proposal(20, 0);
    let built = planned(&first, None);
    let token = waits(entity.propose(Lane::Now, first));
    assert!(entity.install(token, built, None).installed());
    let second = proposal(20, 0);
    let shown = entity.current().revision().expect("shown").clone();
    let built = planned(&second, Some(&shown));
    let token = waits(entity.propose(Lane::Now, second));
    let before = drops.kept_let_go();
    assert!(entity.install(token, built, Some(shown.id())).installed());
    assert_eq!(drops.kept_let_go(), before + 1, "the untaken plan let go");
}
