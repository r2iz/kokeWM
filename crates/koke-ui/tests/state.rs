// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the table of masks and combinations (m6-plan 4.3a: the state space and masks, the
//! meaning of the atoms), and the matchers (exact, prefix, glob).

use koke_ui::limits::TITLE_BYTES;
use koke_ui::{
    Atom, Combination, Mask, MatchField, MatchKind, Matcher, StateAtom, StateSet, StateSpace,
    WindowFacts,
};

fn matcher(field: MatchField, kind: MatchKind, pattern: &str) -> Matcher {
    Matcher {
        field,
        kind,
        pattern: pattern.into(),
    }
}

#[test]
fn a_combination_has_atom_j_in_bit_j() {
    let space = StateSpace {
        atoms: vec![
            Atom::State(StateAtom::Focused),
            Atom::State(StateAtom::Maximized),
            Atom::Matcher(matcher(MatchField::AppId, MatchKind::Exact, "foot")),
        ],
    };
    let facts = |states: &[StateAtom], app_id| WindowFacts {
        states: StateSet::of(states.iter().copied()),
        title: "",
        app_id,
    };
    assert_eq!(space.combination(&facts(&[], "")), Combination(0));
    assert_eq!(
        space.combination(&facts(&[StateAtom::Focused], "")),
        Combination(1)
    );
    assert_eq!(
        space.combination(&facts(&[StateAtom::Maximized], "foot")),
        Combination(6)
    );
    let all = facts(
        &[StateAtom::Focused, StateAtom::Maximized, StateAtom::Urgent],
        "foot",
    );
    assert_eq!(space.combination(&all), Combination(7));
}

#[test]
fn mask_bits_are_least_significant_first() {
    let mask = Mask::of([0, 9, 255]);
    assert_eq!(mask.0[0], 0b1);
    assert_eq!(mask.0[1], 0b10);
    assert_eq!(mask.0[31], 0b1000_0000);
    assert!(mask.holds(Combination(9)));
    assert!(!mask.holds(Combination(8)));
    assert!(Mask::ALL.holds(Combination(200)));
    assert!(!Mask::NONE.holds(Combination(0)));
}

#[test]
fn a_mask_past_its_space() {
    assert!(!Mask::of([0, 1, 2, 3]).past(2));
    assert!(Mask::of([4]).past(2));
    assert!(Mask::ALL.past(7));
    assert!(!Mask::ALL.past(8));
}

#[test]
fn a_masks_dependence_on_atoms() {
    let space = StateSpace {
        atoms: vec![
            Atom::State(StateAtom::Focused),
            Atom::State(StateAtom::Maximized),
        ],
    };
    let is_max = |a: &Atom| *a == Atom::State(StateAtom::Maximized);
    assert!(Mask::of([2, 3]).depends_only_on(&space, is_max));
    assert!(Mask::ALL.depends_only_on(&space, is_max));
    assert!(!Mask::of([3]).depends_only_on(&space, is_max));
}

#[test]
fn state_sets() {
    let mut set = StateSet::of([StateAtom::Hovered, StateAtom::Xwayland]);
    assert!(set.contains(StateAtom::Xwayland));
    assert!(!set.contains(StateAtom::Focused));
    set.set(StateAtom::Xwayland, false);
    assert_eq!(set, StateSet::of([StateAtom::Hovered]));
    let window_states: Vec<_> = StateAtom::ALL
        .iter()
        .filter(|a| a.is_window_state())
        .collect();
    assert_eq!(window_states.len(), 6);
}

#[test]
fn the_matchers_table() {
    let title = |kind, pattern: &str, title: &str| {
        matcher(MatchField::Title, kind, pattern).holds(&WindowFacts {
            title,
            ..WindowFacts::default()
        })
    };
    use MatchKind::{Exact, Glob, Prefix};
    let rows: &[(MatchKind, &str, &str, bool)] = &[
        (Exact, "foot", "foot", true),
        (Exact, "foot", "foot ", false),
        (Prefix, "端末", "端末 — kokeWM", true),
        (Prefix, "末", "端末", false),
        (Glob, "*", "", true),
        (Glob, "?", "", false),
        (Glob, "?", "端", true),
        (Glob, "a*c", "abbbc", true),
        (Glob, "a*c", "abbbd", false),
        (Glob, "*.rs - vim", "main.rs - vim", true),
        (Glob, "a*b*c", "aXbYbZc", true),
        (Glob, "a*b*c", "aXcYb", false),
        (Glob, "[ab]", "a", false),
        (Glob, "[ab]", "[ab]", true),
        (Glob, "**", "anything", true),
    ];
    for &(kind, pattern, text, holds) in rows {
        assert_eq!(
            title(kind, pattern, text),
            holds,
            "{kind:?} {pattern:?} {text:?}"
        );
    }
}

#[test]
fn matchers_read_the_title_cut_to_512_bytes_at_a_character() {
    // 170 three-byte characters are 510 bytes; the 171st would end at 513.
    let long = "端".repeat(171) + "tail";
    let facts = WindowFacts {
        title: &long,
        ..WindowFacts::default()
    };
    assert_eq!(facts.title().len(), 510);
    assert!(facts.title().len() <= TITLE_BYTES);
    let ends_tail = matcher(MatchField::Title, MatchKind::Glob, "*tail");
    assert!(!ends_tail.holds(&facts));
    let app = matcher(MatchField::AppId, MatchKind::Prefix, "org.");
    assert!(app.holds(&WindowFacts {
        app_id: "org.example",
        ..facts
    }));
}

#[test]
fn a_long_glob_against_a_long_title_ends() {
    let pattern = "*a".repeat(128);
    let text = "a".repeat(511) + "b";
    let m = matcher(MatchField::Title, MatchKind::Glob, &pattern);
    assert!(!m.holds(&WindowFacts {
        title: &text,
        ..WindowFacts::default()
    }));
}

/// A set's bits are its atoms in the contract's order: bit n − 1 holds when the contract's
/// `UiStateAtom` n does, 1 HOVERED to 15 HAS_ICON.
#[test]
fn a_sets_bits_are_its_atoms_in_the_contracts_order() {
    assert_eq!(StateSet::of([StateAtom::Hovered]).bits(), 1);
    assert_eq!(StateSet::of([StateAtom::Pressed]).bits(), 2);
    assert_eq!(StateSet::of([StateAtom::Xwayland]).bits(), 1 << 12);
    assert_eq!(StateSet::of([StateAtom::Captured]).bits(), 1 << 13);
    assert_eq!(StateSet::of([StateAtom::HasIcon]).bits(), 1 << 14);
    assert_eq!(StateSet::of(StateAtom::ALL).bits(), (1 << 15) - 1);
}

#[test]
fn stage_5_atoms_are_outside_the_configure_states() {
    assert_eq!(
        StateAtom::ALL[13..],
        [StateAtom::Captured, StateAtom::HasIcon]
    );
    assert!(!StateAtom::Captured.is_window_state());
    assert!(!StateAtom::HasIcon.is_window_state());
}

/// G6 and judgment-log 144.4 (verify-feasibility A-3 (c)): the state word a UI fill's shader
/// reads (ABI version 1, m7-plan 4.7: bit n − 1 holds when the contract's `UiStateAtom` n does,
/// 1 HOVERED to 13 XWAYLAND) is `fill_bits`, which leaves the captured state out, so that a
/// share never changes what a fill draws nor its cache's key.
#[test]
fn the_fill_word_leaves_stage_5_atoms_out() {
    assert_eq!(StateSet::of([StateAtom::Hovered]).fill_bits(), 1);
    assert_eq!(StateSet::of([StateAtom::Xwayland]).fill_bits(), 1 << 12);
    assert_eq!(
        StateSet::of([StateAtom::Hovered, StateAtom::Captured]).fill_bits(),
        1
    );
    assert_eq!(StateSet::of([StateAtom::HasIcon]).fill_bits(), 0);
    assert_eq!(StateSet::of(StateAtom::ALL).fill_bits(), (1 << 13) - 1);
}
