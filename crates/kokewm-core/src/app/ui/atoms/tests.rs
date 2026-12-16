// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: `app::ui::atoms` (m6-plan 3.59, 4.3a): the window states wait for their configure's
//! commit while the other atoms change at once, `urgent` comes from a refused activation
//! without focus and goes with focus, `xwayland` is the satellite's windows' alone, and the
//! matchers run again only for a new title or app id, each in time linear in its lengths.

use std::time::Duration;

use koke_time::Clock;

use koke_ui::{
    Atom, Combination, MatchField, MatchKind, Matcher, StateAtom, StateSet, StateSpace, WindowFacts,
};

use super::{MatchCache, WindowAtoms, WindowStates};
use crate::app::clock::MonotonicClock;

fn maximized() -> WindowStates {
    WindowStates {
        maximized: true,
        ..WindowStates::default()
    }
}

#[test]
fn a_window_state_waits_for_its_commit_and_the_others_change_at_once() {
    let mut atoms = WindowAtoms::new(false);
    atoms.configure(maximized());
    assert!(
        !atoms.now().contains(StateAtom::Maximized),
        "not before the commit"
    );
    assert!(
        atoms
            .configured()
            .is_some_and(|s| s.contains(StateAtom::Maximized))
    );
    assert!(atoms.set(StateAtom::Hovered, true));
    assert!(!atoms.set(StateAtom::Hovered, true), "no change");
    assert!(atoms.now().contains(StateAtom::Hovered), "at once");
    assert!(
        atoms
            .configured()
            .is_some_and(|s| s.contains(StateAtom::Hovered)),
        "and in what the configure waits with"
    );
    assert!(atoms.commit());
    assert!(atoms.now().contains(StateAtom::Maximized));
    assert_eq!(atoms.configured(), None);
    assert!(!atoms.commit(), "nothing waits");
}

#[test]
fn a_newer_configure_replaces_the_one_that_waits() {
    let mut atoms = WindowAtoms::new(false);
    atoms.configure(maximized());
    atoms.configure(WindowStates::default());
    assert!(
        !atoms.commit(),
        "maximize, then restore before the commit: no change"
    );
    assert_eq!(atoms.now(), StateSet::default());
}

#[test]
fn urgent_comes_from_a_refused_activation_and_goes_with_focus() {
    let mut atoms = WindowAtoms::new(false);
    assert!(atoms.activation_refused());
    assert!(atoms.now().contains(StateAtom::Urgent));
    assert!(atoms.focus(true));
    assert!(!atoms.now().contains(StateAtom::Urgent), "focus ends it");
    assert!(
        !atoms.activation_refused(),
        "a window with the focus is not urgent"
    );
    assert!(atoms.focus(false));
    assert!(!atoms.now().contains(StateAtom::Urgent));
    assert!(atoms.activation_refused());
    assert!(!atoms.focus(false), "losing a focus it has not: no change");
    assert!(atoms.now().contains(StateAtom::Urgent));
}

#[test]
fn xwayland_holds_of_the_satellite_s_windows_alone() {
    assert!(WindowAtoms::new(true).now().contains(StateAtom::Xwayland));
    assert!(!WindowAtoms::new(false).now().contains(StateAtom::Xwayland));
}

#[test]
fn window_states_go_over_a_set_and_back() {
    let states = WindowStates {
        maximized: true,
        snapped_left: true,
        snapped_bottom: true,
        ..WindowStates::default()
    };
    let set = states.over(StateSet::of([StateAtom::Focused, StateAtom::Fullscreen]));
    assert!(set.contains(StateAtom::Focused));
    assert!(!set.contains(StateAtom::Fullscreen));
    assert_eq!(WindowStates::of(set), states);
}

fn matcher(field: MatchField, kind: MatchKind, pattern: &str) -> Matcher {
    Matcher {
        field,
        kind,
        pattern: pattern.to_owned(),
    }
}

#[test]
fn matchers_run_again_only_for_a_new_title_or_app_id() {
    let space = StateSpace {
        atoms: vec![
            Atom::State(StateAtom::Hovered),
            Atom::Matcher(matcher(MatchField::Title, MatchKind::Prefix, "Mail")),
            Atom::Matcher(matcher(MatchField::AppId, MatchKind::Exact, "org.a")),
        ],
    };
    let mut atoms = WindowAtoms::new(false);
    atoms.set_title("Mail - inbox");
    atoms.set_app_id("org.a");
    let mut cache = MatchCache::default();
    assert_eq!(
        cache.combination(&space, &atoms.facts(atoms.now())),
        Combination(0b110)
    );
    assert_eq!(cache.runs(), 2);
    atoms.set(StateAtom::Hovered, true);
    assert_eq!(
        cache.combination(&space, &atoms.facts(atoms.now())),
        Combination(0b111)
    );
    assert_eq!(cache.runs(), 2, "hover runs no matcher");
    assert!(atoms.set_title("Calendar"));
    cache.forget();
    assert_eq!(
        cache.combination(&space, &atoms.facts(atoms.now())),
        Combination(0b101)
    );
    assert_eq!(cache.runs(), 4);
}

/// The table of the matchers (m6-plan U5's L0): exact, prefix and glob, on the title cut to
/// 512 bytes and on the app id.
#[test]
fn the_matchers_table() {
    let facts = |title: &'static str, app_id: &'static str| WindowFacts {
        states: StateSet::default(),
        title,
        app_id,
    };
    use MatchKind::{Exact, Glob, Prefix};
    let cases = [
        (Exact, "org.a", "org.a", true),
        (Exact, "org.a", "org.ab", false),
        (Prefix, "org.", "org.ab", true),
        (Prefix, "org.ab", "org.", false),
        (Glob, "org.*", "org.ab", true),
        (Glob, "org.?", "org.ab", false),
        (Glob, "org.??", "org.ab", true),
        (Glob, "*.ab", "org.ab", true),
        (Glob, "*", "", true),
        (Glob, "?", "", false),
        (Glob, "?", "é", true),
        (Glob, "a*b*c", "aXXbYYc", true),
        (Glob, "a*b*c", "aXXcYYb", false),
    ];
    for (kind, pattern, app_id, expected) in cases {
        assert_eq!(
            matcher(MatchField::AppId, kind, pattern).holds(&facts("", app_id)),
            expected,
            "{kind:?} {pattern:?} on {app_id:?}"
        );
    }
    let long = "x".repeat(600);
    let cut = "x".repeat(512);
    let long_title = WindowFacts {
        states: StateSet::default(),
        title: &long,
        app_id: "",
    };
    assert!(
        matcher(MatchField::Title, MatchKind::Exact, &cut).holds(&long_title),
        "the title is cut to 512 bytes"
    );
}

/// A pattern of 256 bytes against a title of 512 (m6-plan 4.11: two fingers, at most 131,072
/// steps): the worst stars and near misses take no more than a pass of each against the
/// other, not a backtracking search.
#[test]
fn the_longest_glob_on_the_longest_title_is_linear() {
    let pattern = format!("{}b", "*a".repeat(127));
    assert_eq!(pattern.len(), 255);
    let title = "a".repeat(512);
    let facts = WindowFacts {
        states: StateSet::default(),
        title: &title,
        app_id: "",
    };
    let glob = matcher(MatchField::Title, MatchKind::Glob, &pattern);
    let start = MonotonicClock.now();
    for _ in 0..10 {
        assert!(!glob.holds(&facts));
    }
    let took = MonotonicClock.now().saturating_duration_since(start) / 10;
    assert!(
        took < Duration::from_millis(50),
        "one match took {took:?} (a backtracking glob takes years)"
    );
}
