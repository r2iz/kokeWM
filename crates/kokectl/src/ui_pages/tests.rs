// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: `debug ui WINDOW`'s pages (CP-M6-3 G5-2): each page of the revision the first told is
//! asked for in turn and joined; a changed revision starts again, a few times.

use koke_ipc::reply::{Ui, UiInsets, UiWindow};
use koke_ipc::{ErrorCode, Request, Response, TextPage, WindowSelector};

use super::{UiPages, UiPagesEnd};
use crate::client::Conversation as _;

fn page(revision: u64, text: &str, next: Option<u64>) -> Response {
    page_of("a.1", revision, text, next)
}

fn page_of(window: &str, revision: u64, text: &str, next: Option<u64>) -> Response {
    Response::ok(&Ui {
        counts: vec![],
        windows: vec![UiWindow {
            id: window.into(),
            app_id: "foot".into(),
            shows: "decorated".into(),
            revision: Some(revision),
            insets: UiInsets::default(),
            nodes: 4,
            text: Some(text.into()),
            text_next: next,
        }],
    })
}

fn asks(revision: u64, from: u64) -> Request {
    Request::DebugUi {
        window: Some("a.1".into()),
        text_page: Some(TextPage { revision, from }),
    }
}

fn refused() -> Response {
    Response::error(ErrorCode::Refused, "another revision")
}

/// The conversation's end of `answer`: the answer as kokectl prints it.
fn answered(answer: Response) -> Result<Request, UiPagesEnd> {
    Err(UiPagesEnd::Answer(answer))
}

fn malformed(end: Result<Request, UiPagesEnd>) -> bool {
    matches!(end, Err(UiPagesEnd::Malformed(_)))
}

#[test]
fn the_pages_are_asked_in_turn_and_joined_into_one_answer() {
    let mut pages = UiPages::of("a.1".into());
    assert_eq!(
        pages.first(),
        Request::DebugUi {
            window: Some("a.1".into()),
            text_page: None
        }
    );
    assert_eq!(pages.answer(page(7, "ab", Some(2))), Ok(asks(7, 2)));
    assert_eq!(pages.answer(page(7, "cd", Some(4))), Ok(asks(7, 4)));
    assert_eq!(
        pages.answer(page(7, "e", None)),
        answered(page(7, "abcde", None))
    );
}

/// The focus may move between the pages: they are all of the window the first one named.
#[test]
fn the_later_pages_of_the_focused_window_are_asked_by_its_identifier() {
    let mut pages = UiPages::of(WindowSelector::Focused);
    let first = Request::DebugUi {
        window: Some(WindowSelector::Focused),
        text_page: None,
    };
    assert_eq!(pages.first(), first);
    assert_eq!(pages.answer(page(7, "ab", Some(2))), Ok(asks(7, 2)));
    assert_eq!(pages.answer(page(7, "cd", Some(4))), Ok(asks(7, 4)));
    // Another revision: again from the first page, still of that window.
    let again = Request::DebugUi {
        window: Some("a.1".into()),
        text_page: None,
    };
    assert_eq!(pages.answer(refused()), Ok(again));
    assert!(malformed(pages.answer(page_of("b.2", 8, "xy", None))));
}

#[test]
fn a_text_in_one_page_and_a_refusal_are_the_answer_as_it_came() {
    let mut pages = UiPages::of("a.1".into());
    assert_eq!(
        pages.answer(page(7, "ab", None)),
        answered(page(7, "ab", None))
    );
    let mut pages = UiPages::of("a.1".into());
    let missing = Response::error(ErrorCode::NotFound, "no such window");
    assert_eq!(pages.answer(missing.clone()), answered(missing));
}

#[test]
fn a_changed_revision_starts_again_a_few_times() {
    let mut pages = UiPages::of("a.1".into());
    let first = pages.first();
    assert_eq!(pages.answer(page(7, "ab", Some(2))), Ok(asks(7, 2)));
    assert_eq!(pages.answer(refused()), Ok(first.clone()));
    assert_eq!(pages.answer(page(8, "xy", Some(2))), Ok(asks(8, 2)));
    assert_eq!(
        pages.answer(page(8, "z", None)),
        answered(page(8, "xyz", None))
    );

    let mut pages = UiPages::of("a.1".into());
    for _ in 0..2 {
        assert_eq!(pages.answer(page(7, "ab", Some(2))), Ok(asks(7, 2)));
        assert_eq!(pages.answer(refused()), Ok(first.clone()));
    }
    assert_eq!(pages.answer(page(9, "ab", Some(2))), Ok(asks(9, 2)));
    assert_eq!(
        pages.answer(refused()),
        answered(refused()),
        "the third start is the last"
    );
}

// CP-M6-4's H5-2 and H5-3: a later page that is not the next of the same window's revision is
// an answer kokectl does not understand (exit 3), not a refusal of kokeWM's (exit 1).

#[test]
fn pages_that_do_not_go_on_are_not_understood() {
    let mut pages = UiPages::of("a.1".into());
    assert_eq!(pages.answer(page(7, "ab", Some(2))), Ok(asks(7, 2)));
    assert!(malformed(pages.answer(page(7, "cd", Some(2)))));
}

#[test]
fn a_later_page_of_another_revision_or_window_is_not_understood() {
    let mut pages = UiPages::of("a.1".into());
    assert_eq!(pages.answer(page(7, "ab", Some(2))), Ok(asks(7, 2)));
    assert!(malformed(pages.answer(page(8, "cd", None))));
    let mut pages = UiPages::of("a.1".into());
    assert_eq!(pages.answer(page(7, "ab", Some(2))), Ok(asks(7, 2)));
    assert!(malformed(pages.answer(page_of("b.2", 7, "cd", None))));
}

#[test]
fn a_page_whose_next_start_is_not_its_end_is_not_understood() {
    // The first page: its next start is past its text.
    let mut pages = UiPages::of("a.1".into());
    assert!(malformed(pages.answer(page(7, "ab", Some(3)))));
    // A later one: its next start falls short of its end, or overflows.
    let mut pages = UiPages::of("a.1".into());
    assert_eq!(pages.answer(page(7, "ab", Some(2))), Ok(asks(7, 2)));
    assert!(malformed(pages.answer(page(7, "cdef", Some(5)))));
    let mut pages = UiPages::of("a.1".into());
    assert_eq!(
        pages.answer(page(7, "ab", Some(u64::MAX - 1))),
        Err(UiPagesEnd::Malformed(
            "its next start is not where the page ends"
        ))
    );
}

#[test]
fn a_first_page_of_another_window_is_not_understood() {
    let mut pages = UiPages::of("a.1".into());
    assert!(malformed(pages.answer(page_of("b.2", 7, "ab", Some(2)))));
}

#[test]
fn a_later_page_without_text_is_not_understood_and_a_refusal_stays_one() {
    let mut pages = UiPages::of("a.1".into());
    assert_eq!(pages.answer(page(7, "ab", Some(2))), Ok(asks(7, 2)));
    assert!(malformed(pages.answer(Response::ok(&Ui {
        counts: vec![],
        windows: vec![],
    }))));
    let mut pages = UiPages::of("a.1".into());
    assert_eq!(pages.answer(page(7, "ab", Some(2))), Ok(asks(7, 2)));
    let failed = Response::error(ErrorCode::Failed, "kokeWM failed");
    assert_eq!(pages.answer(failed.clone()), answered(failed));
}

// FX5B's verifier: a page with no text whose next start is where it began does not go on
// (kokeWM's pages each hold at least a character); kokectl would ask for it again and again
// until its timeout.
#[test]
fn an_empty_page_that_tells_a_next_start_is_not_understood() {
    let mut pages = UiPages::of("a.1".into());
    assert!(malformed(pages.answer(page(7, "", Some(0)))));
    let mut pages = UiPages::of("a.1".into());
    assert_eq!(pages.answer(page(7, "ab", Some(2))), Ok(asks(7, 2)));
    assert!(malformed(pages.answer(page(7, "", Some(2)))));
}

// CP-M6-R R5-2 (J-4881's first page): kokeWM answers a window named by its ID with that one
// window (or `not_found`), and tells a next start only with the revision its pages are of: a
// first page of no window or of several, or one that goes on without a revision, is an answer
// kokectl does not understand (exit 3), not one it prints.

#[test]
fn a_first_page_without_exactly_one_window_is_not_understood() {
    let none = Response::ok(&Ui {
        counts: vec![],
        windows: vec![],
    });
    let one = |id: &str| UiWindow {
        id: id.into(),
        app_id: "foot".into(),
        shows: "decorated".into(),
        revision: Some(7),
        insets: UiInsets::default(),
        nodes: 4,
        text: Some("ab".into()),
        text_next: None,
    };
    let two = Response::ok(&Ui {
        counts: vec![],
        windows: vec![one("a.1"), one("a.1")],
    });
    for first in [none, two] {
        let mut pages = UiPages::of("a.1".into());
        assert_eq!(
            pages.answer(first.clone()),
            Err(UiPagesEnd::Malformed(
                "its first page does not contain exactly one window"
            )),
            "{first:?}"
        );
    }
}

#[test]
fn a_first_page_that_goes_on_without_a_revision_is_not_understood() {
    let Response::Ok(payload) = page(7, "ab", Some(2)) else {
        unreachable!("a page is an answer");
    };
    let mut ui: Ui = koke_ipc::reply::decode(payload).expect("a page");
    ui.windows[0].revision = None;
    let mut pages = UiPages::of("a.1".into());
    assert_eq!(
        pages.answer(Response::ok(&ui)),
        Err(UiPagesEnd::Malformed(
            "its first page goes on without a revision"
        ))
    );
    // Without a next start, the answer is printed as it came, with a revision or without.
    ui.windows[0].text_next = None;
    let mut pages = UiPages::of("a.1".into());
    assert_eq!(pages.answer(Response::ok(&ui)), answered(Response::ok(&ui)));
}
