// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: `app::ui::places` (m6-plan 3.31, 4.3a): the first slot that matches wins, a sync keeps
//! what did not change and tells redeclarations, patches and forgotten slots apart, a window
//! draws its diff's tree, and the windows with a diff are capped.

use std::sync::Arc;

use koke_policy::contract::UiSlotId;
use koke_policy::contract::ui::{UiNodeId, UiOp, UiSetStyle, UiStyle, UiStyleState};
use koke_policy::ui::UiDeclarations;

use super::{DiffNames, Places, WindowKind};
use crate::app::ui::test_support::{
    apply, bar, bar_for, declare, patch, policy_window, rebuilt_bar,
};
use crate::capture::{Names, SharedNames};

fn kind(app_id: &str) -> WindowKind<'_> {
    WindowKind {
        app_id,
        dialog: false,
    }
}

fn opacity(node: u32, opacity: f32) -> UiOp {
    UiOp::SetStyle(UiSetStyle {
        id: UiNodeId(node),
        state: UiStyleState::Base,
        style: Some(UiStyle {
            opacity: Some(opacity),
            ..UiStyle::default()
        }),
    })
}

fn opaque_bar() -> UiOp {
    opacity(2, 1.0)
}

#[test]
fn the_first_slot_that_matches_wins() {
    let declared = apply(
        &UiDeclarations::default(),
        &[
            declare(1, 1, Some(bar_for(20, "org.a"))),
            declare(2, 1, Some(bar(30))),
            declare(3, 1, Some(bar_for(40, "org.b"))),
        ],
        &[],
    );
    let mut places = Places::default();
    let synced = places.sync(&declared);
    assert_eq!(synced.redeclared, [UiSlotId(1), UiSlotId(2), UiSlotId(3)]);
    assert!(synced.reordered);
    assert_eq!(
        places.choose(&kind("org.a")).map(|p| p.id),
        Some(UiSlotId(1))
    );
    assert_eq!(
        places.choose(&kind("org.b")).map(|p| p.id),
        Some(UiSlotId(2)),
        "an earlier slot for every window wins over a later match"
    );
    let only_a = apply(
        &UiDeclarations::default(),
        &[declare(1, 1, Some(bar_for(20, "org.a")))],
        &[],
    );
    places.sync(&only_a);
    assert!(
        places.choose(&kind("org.c")).is_none(),
        "kokeWM's own decoration"
    );
}

#[test]
fn a_sync_keeps_what_did_not_change() {
    let declared = apply(
        &UiDeclarations::default(),
        &[declare(1, 1, Some(bar(20))), declare(2, 1, Some(bar(30)))],
        &[],
    );
    let mut places = Places::default();
    places.sync(&declared);
    let before = Arc::clone(&places.get(UiSlotId(1)).expect("slot 1").tree);
    let synced = places.sync(&declared);
    assert!(synced.is_empty(), "{synced:?}");
    assert!(Arc::ptr_eq(
        &before,
        &places.get(UiSlotId(1)).expect("slot 1").tree
    ));
}

#[test]
fn a_sync_tells_patches_redeclarations_and_slots_gone() {
    let declared = apply(
        &UiDeclarations::default(),
        &[declare(1, 1, Some(bar(20))), declare(2, 1, Some(bar(30)))],
        &[],
    );
    let mut places = Places::default();
    places.sync(&declared);
    let next = apply(
        &declared,
        &[
            patch(1, 1, None, None, vec![opaque_bar()]),
            declare(2, 2, Some(bar(30))),
        ],
        &[],
    );
    let synced = places.sync(&next);
    assert_eq!(synced.patched, [UiSlotId(1)]);
    assert_eq!(
        synced.redeclared,
        [UiSlotId(2)],
        "a new revision, even of the same tree"
    );
    assert!(!synced.reordered);
    assert_eq!(places.get(UiSlotId(2)).map(|p| p.revision), Some(2));
    let gone = apply(&next, &[declare(1, 3, None)], &[]);
    let synced = places.sync(&gone);
    assert_eq!(synced.gone, [UiSlotId(1)]);
    assert!(synced.reordered);
    assert!(places.get(UiSlotId(1)).is_none());
}

#[test]
fn a_window_draws_its_diff_s_tree() {
    let declared = apply(
        &UiDeclarations::default(),
        &[declare(1, 1, Some(bar(20)))],
        &[7, 8],
    );
    let mut places = Places::default();
    places.sync(&declared);
    let diffed = apply(
        &declared,
        &[patch(1, 1, Some(7), None, vec![opaque_bar()])],
        &[7, 8],
    );
    let synced = places.sync(&diffed);
    assert_eq!(synced.diffs, [(UiSlotId(1), policy_window(7))]);
    assert!(places.diff(UiSlotId(1), policy_window(7)).is_some());
    let slot = Arc::clone(places.get(UiSlotId(1)).expect("slot").tree.arc());
    let of_7 = places.tree(UiSlotId(1), policy_window(7)).expect("7's");
    let of_8 = places.tree(UiSlotId(1), policy_window(8)).expect("8's");
    assert!(!Arc::ptr_eq(of_7.arc(), &slot));
    assert!(Arc::ptr_eq(of_8.arc(), &slot));
    assert_eq!(
        of_7.node(koke_ui::NodeId(2)).and_then(|n| n.style.opacity),
        Some(1.0)
    );

    // A redeclaration takes the windows' diffs away (m6-plan 4.3a, the redeclaration).
    let redeclared = apply(&diffed, &[declare(1, 2, Some(bar(20)))], &[7, 8]);
    let synced = places.sync(&redeclared);
    assert_eq!(synced.diffs, [(UiSlotId(1), policy_window(7))]);
    assert!(places.diff(UiSlotId(1), policy_window(7)).is_none());
}

/// ADR-045: a diff keeps the names it was made under through what makes no diff anew.
#[test]
fn a_diff_goes_by_the_names_it_was_made_under() {
    const SLOT: UiSlotId = UiSlotId(1);
    let called = |title: &str| SharedNames::from([Arc::new(Names::new("app", title))]);
    let made = |title: &str| DiffNames::from([((SLOT, policy_window(7)), called(title))]);
    let titles = |places: &Places| -> Vec<String> {
        let diff = places.diff(SLOT, policy_window(7)).expect("a diff");
        (diff.under().iter())
            .map(|names| match names.are_lost() {
                true => "lost".to_owned(),
                false => names.title.clone(),
            })
            .collect()
    };
    let after = |declared: &UiDeclarations, change| apply(declared, &[change], &[7]);
    let base = after(
        &UiDeclarations::default(),
        declare(1, 1, Some(rebuilt_bar(20))),
    );
    let mut places = Places::default();
    places.sync(&base);
    let diffed = after(&base, patch(1, 1, Some(7), None, vec![opaque_bar()]));
    places.sync_batch(&diffed, &made("bank"));
    assert_eq!(titles(&places), ["bank"]);

    // The slot's own patch, and another's declaration.
    let patched = after(&diffed, patch(1, 1, None, None, vec![opacity(3, 0.5)]));
    let synced = places.sync_batch(&patched, &DiffNames::new());
    assert_eq!(synced.diffs, [(SLOT, policy_window(7))], "on the new tree");
    assert_eq!(titles(&places), ["bank"]);
    let more = after(&patched, declare(2, 1, Some(bar(20))));
    places.sync_batch(&more, &DiffNames::new());
    assert_eq!(titles(&places), ["bank"]);

    // The host makes the same diff once more.
    assert!(!places.made_again(SLOT, policy_window(7), &called("bank")));
    assert!(places.made_again(SLOT, policy_window(7), &called("news")));
    assert_eq!(titles(&places), ["news"]);

    // Declarations that came another way: as it was, or of names nobody kept.
    assert!(places.sync(&more).is_empty());
    assert_eq!(titles(&places), ["news"]);
    places.sync(&after(
        &more,
        patch(1, 1, Some(7), None, vec![opacity(2, 0.25)]),
    ));
    assert_eq!(titles(&places), ["lost"]);
}

/// A slot that asks for no rebuild of a name says that what it makes holds none.
#[test]
fn a_diff_of_a_slot_that_reads_no_name_goes_by_none() {
    let slot = UiSlotId(1);
    let declared = apply(
        &UiDeclarations::default(),
        &[
            declare(1, 1, Some(bar(20))),
            patch(1, 1, Some(7), None, vec![opaque_bar()]),
        ],
        &[7],
    );
    let bank = SharedNames::from([Arc::new(Names::new("app", "bank"))]);
    let made = DiffNames::from([((slot, policy_window(7)), Arc::clone(&bank))]);
    let mut places = Places::default();
    places.sync_batch(&declared, &made);
    assert!(!places.made_again(slot, policy_window(7), &bank));
    let mut elsewhere = Places::default();
    elsewhere.sync(&declared);
    for places in [places, elsewhere] {
        let diff = places.diff(slot, policy_window(7)).expect("a diff");
        assert!(diff.under().is_empty());
    }
}

#[test]
fn the_windows_with_a_diff_are_capped_and_the_earlier_ones_keep_theirs() {
    let windows = [1, 2, 3];
    let declared = apply(
        &UiDeclarations::default(),
        &[
            declare(1, 1, Some(bar(20))),
            patch(1, 1, Some(3), None, vec![opaque_bar()]),
        ],
        &windows,
    );
    let mut places = Places::with_diff_cap(2);
    places.sync(&declared);
    let more = apply(
        &declared,
        &[
            patch(1, 1, Some(1), None, vec![opaque_bar()]),
            patch(1, 1, Some(2), None, vec![opaque_bar()]),
        ],
        &windows,
    );
    places.sync(&more);
    assert!(
        places.diff(UiSlotId(1), policy_window(3)).is_some(),
        "it had one first"
    );
    let kept = [1, 2]
        .iter()
        .filter(|&&n| places.diff(UiSlotId(1), policy_window(n)).is_some())
        .count();
    assert_eq!(kept, 1, "one more under the cap of 2");
    assert_eq!(places.over_cap(), 1);
}

/// J-4480 (J-4543 amended): a declaration whose backdrop says `under_client` on a node other
/// than its root is warned when its tree is made (a declaration, a patch), not at each sync
/// that keeps the tree (a sync follows every change of the policy's UI).
#[test]
fn under_client_off_the_root_is_warned_when_its_tree_is_made() {
    use koke_policy::contract::ui::UiBackdrop;
    use tracing::Level;

    use crate::testkit::log_capture::capture;
    let mut misplaced = bar(20);
    misplaced.root.children[0].hover = Some(UiStyle {
        backdrop: Some(UiBackdrop {
            blur_radius: 8.0,
            saturation: None,
            tint: 0x1020_3040,
            under_client: Some(false),
        }),
        ..UiStyle::default()
    });
    let warned = |places: &mut Places, declared: &UiDeclarations| {
        let (_, log) = capture(|| places.sync(declared));
        log.at_or_above(Level::WARN)
            .iter()
            .filter(|e| e.message.contains("under_client"))
            .count()
    };
    let declared = apply(
        &UiDeclarations::default(),
        &[declare(1, 1, Some(misplaced))],
        &[],
    );
    let mut places = Places::default();
    assert_eq!(warned(&mut places, &declared), 1, "declared");
    assert_eq!(warned(&mut places, &declared), 0, "kept: not again");
    let patched = apply(
        &declared,
        &[patch(1, 1, None, None, vec![opaque_bar()])],
        &[],
    );
    assert_eq!(
        warned(&mut places, &patched),
        1,
        "patched: its tree is made anew"
    );
    assert_eq!(warned(&mut places, &patched), 0);
}
