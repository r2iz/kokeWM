// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m7-plan C16-6; J-5721, J-5801): a tree whose last reference a declaration, a lane's
//! proposal or a hand-over's hold lets go of on the main loop's thread goes, with the released
//! revisions, to where the layout worker drops them (`revision::DeferredDrops`), not dropped
//! there: a redeclaration of the largest tree (Crowded) before its layout came, and the
//! redeclaration of a slot no window takes, end no large tree on the main thread.

use std::sync::{Arc, Weak};

use koke_policy::contract::UiSlotId;
use koke_ui::Tree;

use super::{App, wide, with_match};
use crate::app::ui::revision::DeferredDrops;
use crate::app::ui::revision::audit::On;
use crate::app::ui::test_support::declare;
use crate::app::ui::test_support::largest::{Dress, largest};

/// Drops what the main loop's thread kept of its drops on another thread, as the worker does.
fn drop_on_the_worker(drops: &DeferredDrops) {
    let released = drops.take();
    std::thread::spawn(move || drop(released))
        .join()
        .expect("dropped");
}

/// Loops, the worker building and the configures committed, until nothing is left.
fn settle(app: &mut App) {
    for serial in 1..=8 {
        let ran = app.run();
        for id in ran.configures {
            let now = app.now();
            app.ui.configured(id, serial, now);
            app.ui.committed(id, serial);
        }
        app.worker.finish();
        if !ran.busy && app.worker.requests() == 0 {
            app.run();
            return;
        }
    }
    panic!("the windows never settled");
}

#[test]
fn a_redeclaration_of_the_largest_tree_drops_no_large_tree_on_the_main_thread() {
    let drops = DeferredDrops::begin();
    let mut app = App::new();
    app.ui.set_own(Some(Arc::new(largest(Dress::Crowded))));
    app.map(1);
    settle(&mut app);
    assert!(app.top(1).is_some(), "the window draws kokeWM's own tree");

    // Redeclared, and redeclared again before the layout of the second was built: the second
    // tree's holders are kokeWM's own declaration, the window's proposal and the job waiting on
    // the worker, and the proposal lets go of it before the newer request replaces the job.
    let second = Arc::new(largest(Dress::Crowded));
    let watched: Weak<Tree> = Arc::downgrade(&second);
    app.ui.set_own(Some(second));
    app.run();
    assert_eq!(app.worker.requests(), 1, "the second tree's job waits");
    app.ui.set_own(Some(Arc::new(largest(Dress::Crowded))));
    app.run();
    assert!(
        watched.strong_count() > 0,
        "the second tree's last reference went on the main thread"
    );

    // A slot no window takes, redeclared: its declaration held its tree alone.
    app.batch(&[declare(2, 1, Some(with_match(wide(3000, 20), "nobody")))]);
    let slot: Weak<Tree> =
        Arc::downgrade(app.ui.places.get(UiSlotId(2)).expect("declared").tree.arc());
    app.batch(&[declare(2, 2, Some(with_match(wide(3001, 20), "nobody")))]);
    assert!(
        slot.strong_count() > 0,
        "the slot's tree's last reference went on the main thread"
    );
    assert_eq!(app.audit.large_trees_dropped(On::Loop), 0);

    drop_on_the_worker(&drops);
    assert_eq!(watched.strong_count(), 0, "dropped on the worker");
    assert_eq!(slot.strong_count(), 0, "dropped on the worker");
    assert_eq!(app.audit.large_trees_dropped(On::Loop), 0);
    assert!(
        app.audit.large_trees_dropped(On::Worker) >= 2,
        "the two trees' last drops counted on the worker"
    );
}

/// Without a thread that defers drops (no worker to drop them), a holder's tree drops in place.
#[test]
fn without_deferred_drops_a_held_tree_drops_in_place() {
    let tree = Arc::new(largest(Dress::Bare));
    let watched = Arc::downgrade(&tree);
    drop(crate::app::ui::revision::HeldTree::new(tree));
    assert_eq!(watched.strong_count(), 0);
}

/// An unchanged redeclaration (the same revision, the same declaration) keeps the slot's tree:
/// the declaration converted to compare it, as large to drop as the tree, goes off the loop too.
#[test]
fn an_unchanged_redeclaration_lets_go_of_its_converted_declaration_off_the_loop() {
    let drops = DeferredDrops::begin();
    let mut app = App::new();
    app.batch(&[declare(2, 1, Some(with_match(wide(3000, 20), "nobody")))]);
    drop(drops.take());
    let tree: Weak<Tree> =
        Arc::downgrade(app.ui.places.get(UiSlotId(2)).expect("declared").tree.arc());

    let declared = app.declared.clone();
    let now = app.now();
    app.ui.declarations(&declared, now);
    let kept = app.ui.places.get(UiSlotId(2)).expect("declared").tree.arc();
    assert!(
        std::ptr::eq(Arc::as_ptr(kept), tree.as_ptr()),
        "the tree kept"
    );
    assert_eq!(
        drops.kept_let_go(),
        1,
        "the converted declaration waits to be dropped off the loop"
    );
    drop_on_the_worker(&drops);
}
