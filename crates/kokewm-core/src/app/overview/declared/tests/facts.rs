// SPDX-License-Identifier: GPL-3.0-or-later
//! What the app derives from the scene (CX2-9, J-5383, J-5498): whether an output change ends
//! the mode, and the draw paths whose trials and budgets it opens through.

use std::collections::BTreeSet;

use super::super::facts::{DrawPath, draw_paths, ends_on_output_change};
use super::super::mode::{Source, View};
use super::template;

#[test]
fn today_s_four_modes_map_to_their_paths_and_only_the_windows_in_place_go_on() {
    let expo = [template(View::Group, true)];
    let cube = [template(View::Group, true)];
    let switcher = [template(View::Window, true)];
    let fast = [template(View::WindowsInPlace, true)];
    let paths = |source, templates: &[_]| draw_paths(source, templates);
    assert_eq!(
        paths(Source::GroupGrid, &expo),
        BTreeSet::from([DrawPath::Expo])
    );
    assert_eq!(
        paths(Source::GroupRow, &cube),
        BTreeSet::from([DrawPath::Cube])
    );
    assert_eq!(
        paths(Source::OutputWindows, &switcher),
        BTreeSet::from([DrawPath::Switcher])
    );
    assert_eq!(paths(Source::ShownOutputWindows, &fast), BTreeSet::new());
    assert!(ends_on_output_change(&expo));
    assert!(ends_on_output_change(&switcher));
    assert!(!ends_on_output_change(&fast));
    assert!(
        !ends_on_output_change(&[]),
        "nothing shown: nothing laid out"
    );
}

/// Source and view are declared apart: a mixed mode uses every path of its views, and one
/// miniature or face among windows in place ends it on an output change.
#[test]
fn a_mixed_mode_uses_each_of_its_paths() {
    let mixed = [
        template(View::WindowsInPlace, true),
        template(View::Window, true),
        template(View::Group, false),
    ];
    assert_eq!(
        draw_paths(Source::ShownOutputWindows, &mixed),
        BTreeSet::from([DrawPath::Expo, DrawPath::Switcher])
    );
    assert_eq!(
        draw_paths(Source::GroupRow, &mixed),
        BTreeSet::from([DrawPath::Cube, DrawPath::Switcher])
    );
    assert!(ends_on_output_change(&mixed));
    assert!(ends_on_output_change(&mixed[..2]));
    assert_eq!(
        draw_paths(Source::GroupRow, &[template(View::Window, true)]),
        BTreeSet::from([DrawPath::Switcher]),
        "GROUP_ROW's miniatures of windows"
    );
}
