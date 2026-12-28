// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: `app::ui::rebuild::said`: what a window was called as the policy may have made a tree for
//! it, by the notice the tree answers.

use super::{MAX_NAMES, Said};
use crate::capture::SharedNames;

/// As `APP_ID/TITLE`, or `lost`.
fn spelled(names: &SharedNames) -> Vec<String> {
    (names.iter())
        .map(|names| match names.are_lost() {
            true => "lost".to_owned(),
            false => format!("{}/{}", names.app_id, names.title),
        })
        .collect()
}

fn taken(said: &mut Said, answers: Option<u32>) -> Vec<String> {
    spelled(&said.taken(answers))
}

#[test]
fn an_answer_is_of_what_the_window_was_called_from_its_notice_on() {
    let mut said = Said::new(("work", "first"));
    said.was_told(1);
    said.is_called(("work", "second"));
    assert_eq!(taken(&mut said, Some(1)), ["work/first", "work/second"]);

    said.was_told(2);
    said.is_called(("personal", "second"));
    said.is_called(("personal", "third"));
    let since = ["work/second", "personal/second", "personal/third"];
    assert_eq!(taken(&mut said, Some(2)), since, "each pair whole");
    said.was_told(3);
    assert_eq!(taken(&mut said, Some(3)), ["personal/third"]);
}

#[test]
fn a_name_that_comes_back_counts_once() {
    let mut said = Said::new(("work", "news"));
    said.was_told(1);
    said.is_called(("work", "bank"));
    said.is_called(("work", "news"));
    said.is_called(("work", "news"));
    assert_eq!(taken(&mut said, Some(1)), ["work/bank", "work/news"]);
}

/// The policy may still read what it was told of last, until its answer tells otherwise.
#[test]
fn a_tree_of_no_notice_is_of_all_names_since_the_last_answer_s_notice() {
    let mut said = Said::new(("work", "first"));
    assert_eq!(
        taken(&mut said, None),
        ["work/first", "lost"],
        "unknown yet"
    );
    said.was_told(1);
    assert_eq!(taken(&mut said, Some(1)), ["work/first"]);
    said.is_called(("work", "second"));
    said.was_told(2);
    said.is_called(("work", "third"));
    let since = ["work/first", "work/second", "work/third"];
    assert_eq!(taken(&mut said, None), since);
    assert_eq!(taken(&mut said, None), since, "it tells nothing");
    assert_eq!(taken(&mut said, Some(2)), since[1..]);
    assert_eq!(taken(&mut said, None), since[1..]);
}

#[test]
fn a_window_called_the_same_all_along_has_no_other_name() {
    let mut said = Said::new(("work", "news"));
    said.was_told(1);
    said.taken(Some(1));
    for id in 2..200 {
        said.was_told(id);
        assert_eq!(taken(&mut said, None), ["work/news"], "{id}");
        assert_eq!(taken(&mut said, Some(id)), ["work/news"], "{id}");
    }
}

#[test]
fn past_the_names_kept_a_tree_may_be_of_any() {
    let mut said = Said::new(("work", "first"));
    said.was_told(1);
    for n in 1..MAX_NAMES {
        said.is_called(("work", &format!("title {n}")));
    }
    let names = taken(&mut said, Some(1));
    assert_eq!(names.len(), MAX_NAMES);
    assert_eq!(names[0], "work/first");
    said.is_called(("work", "one more"));
    let names = taken(&mut said, Some(1));
    assert_eq!(names.len(), MAX_NAMES + 1);
    assert_eq!(names[MAX_NAMES], "lost");
    assert!(!names.contains(&"work/first".to_owned()));

    said.was_told(2);
    assert_eq!(taken(&mut said, Some(2)), ["work/one more"], "known again");
}

#[test]
fn a_notice_is_known_by_its_place_while_it_is_one_of_the_last() {
    let mut said = Said::new(("work", "news"));
    assert_eq!(said.place_of(1), None);
    // The numbers only tell one from another.
    let told: Vec<u32> = (0..70)
        .map(|n| (u32::MAX - 3).wrapping_add(7 * n))
        .collect();
    for id in &told {
        said.was_told(*id);
    }
    let places: Vec<u64> = told.iter().filter_map(|id| said.place_of(*id)).collect();
    assert_eq!(places, (7..=70).collect::<Vec<u64>>());
    assert_eq!(said.answered(), None);
    said.taken(Some(told[68]));
    assert_eq!(said.answered(), Some(69));
    said.taken(None);
    assert_eq!(said.answered(), Some(69));
}

/// The next host reads the world as it is.
#[test]
fn the_next_host_makes_a_tree_of_what_the_window_is_called_since_it_came() {
    let mut said = Said::new(("work", "bank"));
    said.was_told(1);
    said.taken(Some(1));
    said.is_called(("work", "news"));
    said.next_host();
    assert_eq!(said.place_of(1), None);
    assert_eq!(said.answered(), None);
    assert_eq!(taken(&mut said, None), ["work/news"]);
    said.is_called(("work", "weather"));
    assert_eq!(taken(&mut said, None), ["work/news", "work/weather"]);
    said.was_told(2);
    assert_eq!(taken(&mut said, Some(2)), ["work/weather"]);
}

#[test]
fn a_tree_of_another_name_needs_a_notice_told_since_the_window_is_called_so() {
    let mut said = Said::new(("work", "bank"));
    said.was_told(1);
    let own = said.taken(Some(1));
    assert!(said.former_in(&own).is_empty(), "of its own name");

    said.is_called(("work", "news"));
    assert!(!said.former_in(&own).is_empty());
    said.was_told(2);
    assert!(said.former_in(&own).is_empty(), "its answer is to come");
    let own = said.taken(Some(2));
    assert!(said.former_in(&own).is_empty());

    // One of no notice after the last answer: the host is asked once more.
    said.is_called(("work", "weather"));
    said.was_told(3);
    said.taken(Some(3));
    said.is_called(("work", "news"));
    said.was_told(4);
    let early = said.taken(Some(3));
    assert_eq!(spelled(&early), ["work/weather", "work/news"]);
    assert!(said.former_in(&early).is_empty(), "the last one is to come");
    assert!(
        said.former_in(&SharedNames::default()).is_empty(),
        "of no name"
    );
}
