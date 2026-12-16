// SPDX-License-Identifier: GPL-3.0-or-later
//! The I1 table (m2-plan stage 7): protocol traces of the relay, with clients as names and
//! surfaces as numbers.

use koke_geom::{Point, Rect, Size};

use super::{
    ChangeCause, ContentType, Focused, InputMethod, InputMethodEvent, InputMethodId,
    InputMethodRequest, PopupAnchor, Relay, RelayAction, RelayActions, RelayEvent, Sender,
    SurfaceLocal, TextInputEvent, TextInputId, TextInputRequest,
};
use crate::ime::text::{MAX_TEXT_BYTES, Preedit, SurroundingText, Text, TextError};

type TestRelay = Relay<&'static str, u32>;
type Event = RelayEvent<&'static str, u32>;
type Action = RelayAction<u32>;

const GTK: &str = "gtk";
const CHROMIUM: &str = "chromium";
const IM: InputMethodId = InputMethodId(1);
const A: TextInputId = TextInputId(1);
const B: TextInputId = TextInputId(2);

fn focus(client: &'static str, surface: u32) -> Event {
    RelayEvent::Focus(Some(Focused { client, surface }))
}

fn text_input(id: TextInputId, client: &'static str) -> Event {
    RelayEvent::TextInputCreated { id, client }
}

fn ti(id: TextInputId, request: TextInputRequest) -> Event {
    RelayEvent::TextInput { id, request }
}

fn im(request: InputMethodRequest) -> Event {
    RelayEvent::InputMethod { id: IM, request }
}

fn to_ti(id: TextInputId, event: TextInputEvent<u32>) -> Action {
    RelayAction::TextInput { id, event }
}

fn to_im(event: InputMethodEvent) -> Action {
    RelayAction::InputMethod { id: IM, event }
}

fn surrounding(text: &str, cursor: i32) -> TextInputRequest {
    TextInputRequest::SetSurroundingText(SurroundingText::new(text.into(), cursor, cursor))
}

fn told_surrounding(text: &str, cursor: i32) -> Action {
    to_im(InputMethodEvent::SurroundingText(
        SurroundingText::new(text.into(), cursor, cursor).expect("valid surrounding text"),
    ))
}

fn set_preedit(text: &str) -> InputMethodRequest {
    let end = text.len() as i32;
    InputMethodRequest::SetPreeditString(Preedit::new(text.into(), end, end))
}

fn commit(text: &str) -> InputMethodRequest {
    InputMethodRequest::CommitString(Text::new(text.into()))
}

fn preedit(id: TextInputId, text: &str) -> Action {
    let end = text.len() as i32;
    to_ti(
        id,
        TextInputEvent::PreeditString(Preedit::new(text.into(), end, end).expect("valid preedit")),
    )
}

fn commit_string(id: TextInputId, text: &str) -> Action {
    to_ti(
        id,
        TextInputEvent::CommitString(Text::new(text.into()).expect("valid text")),
    )
}

fn cursor(x: i32, y: i32, width: i32, height: i32) -> TextInputRequest {
    TextInputRequest::SetCursorRectangle {
        x,
        y,
        width,
        height,
    }
}

fn shown_at(surface: u32, rect: Option<(i32, i32, i32, i32)>) -> Action {
    let cursor = rect.map(|(x, y, w, h)| {
        Rect::<i32, SurfaceLocal>::new(Point::new(x, y), Size::new(w, h).expect("a size"))
            .expect("a rectangle")
    });
    RelayAction::Popup(Some(PopupAnchor { surface, cursor }))
}

fn hidden() -> Action {
    RelayAction::Popup(None)
}

/// Sends `requests` to the text input `id` (none answers before the commit) and commits.
fn commit_ti(
    relay: &mut TestRelay,
    id: TextInputId,
    requests: Vec<TextInputRequest>,
) -> RelayActions<u32> {
    for request in requests {
        assert_eq!(
            relay.handle(ti(id, request)),
            vec![],
            "a request waits for the commit"
        );
    }
    relay.handle(ti(id, TextInputRequest::Commit))
}

/// Sends `requests` to the input method (none answers before the commit) and commits.
fn commit_im(
    relay: &mut TestRelay,
    requests: Vec<InputMethodRequest>,
    serial: u32,
) -> RelayActions<u32> {
    for request in requests {
        assert_eq!(
            relay.handle(im(request)),
            vec![],
            "a request waits for the commit"
        );
    }
    relay.handle(im(InputMethodRequest::Commit { serial }))
}

/// An input method, and GTK's text input `A` on surface 1 enabled with "abc" around the
/// cursor: the input method is active and has had 1 `done`; `A` has committed once.
fn typing_in_gtk() -> TestRelay {
    let mut relay = TestRelay::default();
    relay.handle(RelayEvent::InputMethodCreated(IM));
    relay.handle(text_input(A, GTK));
    relay.handle(focus(GTK, 1));
    commit_ti(
        &mut relay,
        A,
        vec![TextInputRequest::Enable, surrounding("abc", 3)],
    );
    assert!(relay.im_active());
    relay
}

#[test]
fn enable_activates_the_input_method_with_the_state_and_disable_deactivates_it() {
    let mut relay = TestRelay::default();
    assert_eq!(relay.handle(RelayEvent::InputMethodCreated(IM)), vec![]);
    assert_eq!(relay.handle(text_input(A, GTK)), vec![]);
    assert_eq!(
        relay.handle(focus(GTK, 1)),
        vec![to_ti(A, TextInputEvent::Enter(1))]
    );
    assert!(!relay.im_active());

    assert_eq!(
        commit_ti(
            &mut relay,
            A,
            vec![
                TextInputRequest::Enable,
                surrounding("abc", 3),
                TextInputRequest::SetContentType(ContentType {
                    hint: 0x200,
                    purpose: 0
                }),
                cursor(10, 20, 2, 16),
            ]
        ),
        vec![
            to_im(InputMethodEvent::Activate),
            told_surrounding("abc", 3),
            to_im(InputMethodEvent::TextChangeCause(ChangeCause::InputMethod)),
            to_im(InputMethodEvent::ContentType(ContentType {
                hint: 0x200,
                purpose: 0
            })),
            to_im(InputMethodEvent::Done),
            shown_at(1, Some((10, 20, 2, 16))),
        ]
    );
    assert!(relay.im_active());

    assert_eq!(
        commit_ti(&mut relay, A, vec![TextInputRequest::Disable]),
        vec![
            to_im(InputMethodEvent::Deactivate),
            to_im(InputMethodEvent::Done),
            hidden(),
        ]
    );
    assert!(!relay.im_active());
}

#[test]
fn a_second_input_method_gets_unavailable_and_is_ignored() {
    let mut relay = typing_in_gtk();
    let second = InputMethodId(2);
    assert_eq!(
        relay.handle(RelayEvent::InputMethodCreated(second)),
        vec![RelayAction::InputMethod {
            id: second,
            event: InputMethodEvent::Unavailable
        }]
    );
    for request in [commit("x"), InputMethodRequest::Commit { serial: 0 }] {
        assert_eq!(
            relay.handle(RelayEvent::InputMethod {
                id: second,
                request
            }),
            vec![]
        );
    }
    assert_eq!(
        relay.handle(RelayEvent::InputMethodDestroyed(second)),
        vec![]
    );

    assert!(relay.im_active(), "the first input method is untouched");
    assert_eq!(
        commit_im(&mut relay, vec![commit("あ")], 1),
        vec![
            commit_string(A, "あ"),
            to_ti(A, TextInputEvent::Done { serial: 1 })
        ]
    );
}

#[test]
fn text_inputs_get_enter_only_while_an_input_method_lives() {
    let mut relay = TestRelay::default();
    relay.handle(text_input(A, GTK));
    relay.handle(text_input(B, GTK));
    relay.handle(text_input(TextInputId(3), CHROMIUM));
    assert_eq!(relay.handle(focus(GTK, 1)), vec![], "no input method yet");

    assert_eq!(
        relay.handle(RelayEvent::InputMethodCreated(IM)),
        vec![
            to_ti(A, TextInputEvent::Enter(1)),
            to_ti(B, TextInputEvent::Enter(1)),
        ],
        "every text input of the focused client"
    );
    assert_eq!(
        relay.handle(RelayEvent::InputMethodDestroyed(IM)),
        vec![
            to_ti(A, TextInputEvent::Leave(1)),
            to_ti(B, TextInputEvent::Leave(1)),
        ]
    );
    let next = InputMethodId(7);
    assert_eq!(
        relay.handle(RelayEvent::InputMethodCreated(next)),
        vec![
            to_ti(A, TextInputEvent::Enter(1)),
            to_ti(B, TextInputEvent::Enter(1)),
        ]
    );
    assert_eq!(
        relay.handle(text_input(TextInputId(4), GTK)),
        vec![to_ti(TextInputId(4), TextInputEvent::Enter(1))],
        "a text input made under the focus enters at once"
    );
    assert_eq!(
        relay.handle(RelayEvent::Focus(None)),
        vec![
            to_ti(A, TextInputEvent::Leave(1)),
            to_ti(B, TextInputEvent::Leave(1)),
            to_ti(TextInputId(4), TextInputEvent::Leave(1)),
        ]
    );
}

#[test]
fn a_stale_commit_of_the_input_method_is_dropped() {
    let mut relay = typing_in_gtk();
    relay.handle(text_input(B, CHROMIUM));
    // Chromium enabled its text input before the focus reached it.
    commit_ti(
        &mut relay,
        B,
        vec![TextInputRequest::Enable, surrounding("xyz", 0)],
    );

    // The input method has had done 1 (the activation for A); the focus change brings
    // done 2 (deactivate) and done 3 (activate for B).
    assert_eq!(
        relay.handle(focus(CHROMIUM, 2)),
        vec![
            to_ti(A, TextInputEvent::Leave(1)),
            to_ti(B, TextInputEvent::Enter(2)),
            to_im(InputMethodEvent::Deactivate),
            to_im(InputMethodEvent::Done),
            to_im(InputMethodEvent::Activate),
            told_surrounding("xyz", 0),
            to_im(InputMethodEvent::TextChangeCause(ChangeCause::InputMethod)),
            to_im(InputMethodEvent::Done),
            shown_at(2, None),
        ]
    );
    for serial in [1, 2] {
        assert_eq!(
            commit_im(&mut relay, vec![commit("meant for A")], serial),
            vec![],
            "serial {serial} was before the input method saw B"
        );
    }
    assert_eq!(
        commit_im(&mut relay, vec![commit("for B")], 3),
        vec![
            commit_string(B, "for B"),
            to_ti(B, TextInputEvent::Done { serial: 1 })
        ]
    );
}

#[test]
fn a_stale_commit_cannot_leak_its_text_into_the_next_commit() {
    let mut relay = typing_in_gtk();
    commit_ti(&mut relay, A, vec![TextInputRequest::Disable]);
    commit_ti(&mut relay, A, vec![TextInputRequest::Enable]);
    // Dones: 1 activate, 2 deactivate, 3 activate.
    commit_im(&mut relay, vec![set_preedit("old")], 1);
    assert_eq!(
        commit_im(&mut relay, vec![], 3),
        vec![],
        "the stale commit took its preedit with it"
    );
}

/// B4-03: a commit whose serial counts `done`s the input method was not sent yet is dropped
/// (the protocol: the serial must be the number of `done`s sent), with what it set.
#[test]
fn a_commit_counting_dones_not_yet_sent_is_dropped() {
    for serial in [2, 0x8000_0000] {
        let mut relay = typing_in_gtk();
        assert_eq!(
            commit_im(&mut relay, vec![commit("x")], serial),
            vec![],
            "serial {serial}: 1 done was sent"
        );
        assert_eq!(
            commit_im(&mut relay, vec![set_preedit("か")], 1),
            vec![
                preedit(A, "か"),
                to_ti(A, TextInputEvent::Done { serial: 1 })
            ],
            "serial {serial}: the dropped commit took its text with it"
        );
    }
}

/// B4-03: the serials of fresh commits run from the `done` count after the last
/// (de)activation to the `done`s sent, and wrap.
#[test]
fn the_window_of_fresh_serials_wraps() {
    let mut im = InputMethod::<u32>::new(IM);
    im.fresh_from = u32::MAX;
    im.dones = 1;
    for serial in [u32::MAX, 0, 1] {
        assert!(im.fresh(serial), "{serial} is fresh");
    }
    for serial in [2, u32::MAX - 1] {
        assert!(!im.fresh(serial), "{serial} is not fresh");
    }
}

/// ADR-017 decision 11: a commit made before the input method saw a `done` of the same
/// activation (a change of the surrounding text) still applies: typing fast races it.
#[test]
fn a_commit_racing_a_surrounding_text_done_still_applies() {
    let mut relay = typing_in_gtk();
    assert_eq!(
        commit_ti(&mut relay, A, vec![surrounding("abcd", 4)]),
        vec![
            told_surrounding("abcd", 4),
            to_im(InputMethodEvent::TextChangeCause(ChangeCause::InputMethod)),
            to_im(InputMethodEvent::Done),
        ]
    );
    assert_eq!(
        commit_im(&mut relay, vec![commit("y")], 1),
        vec![
            commit_string(A, "y"),
            to_ti(A, TextInputEvent::Done { serial: 2 })
        ],
        "made before done 2"
    );
}

#[test]
fn an_input_method_that_goes_leaves_an_empty_preedit() {
    let mut relay = typing_in_gtk();
    assert_eq!(
        commit_im(&mut relay, vec![set_preedit("か")], 1),
        vec![
            preedit(A, "か"),
            to_ti(A, TextInputEvent::Done { serial: 1 })
        ]
    );

    assert_eq!(
        relay.handle(RelayEvent::InputMethodDestroyed(IM)),
        vec![
            to_ti(A, TextInputEvent::PreeditString(Preedit::default())),
            to_ti(A, TextInputEvent::Done { serial: 1 }),
            to_ti(A, TextInputEvent::Leave(1)),
            hidden(),
        ]
    );
    assert!(!relay.im_active());

    // A restarted input method finds the text input still enabled.
    let next = InputMethodId(2);
    assert_eq!(
        relay.handle(RelayEvent::InputMethodCreated(next)),
        vec![
            to_ti(A, TextInputEvent::Enter(1)),
            RelayAction::InputMethod {
                id: next,
                event: InputMethodEvent::Activate
            },
            RelayAction::InputMethod {
                id: next,
                event: InputMethodEvent::SurroundingText(
                    SurroundingText::new("abc".into(), 3, 3).expect("valid")
                )
            },
            RelayAction::InputMethod {
                id: next,
                event: InputMethodEvent::TextChangeCause(ChangeCause::InputMethod)
            },
            RelayAction::InputMethod {
                id: next,
                event: InputMethodEvent::Done
            },
            shown_at(1, None),
        ]
    );
}

#[test]
fn an_input_method_without_a_preedit_shown_goes_quietly() {
    let mut relay = typing_in_gtk();
    assert_eq!(
        relay.handle(RelayEvent::InputMethodDestroyed(IM)),
        vec![to_ti(A, TextInputEvent::Leave(1)), hidden()]
    );
}

#[test]
fn a_cursor_rectangle_of_negative_size_is_unknown() {
    let mut relay = typing_in_gtk();
    assert_eq!(
        commit_ti(&mut relay, A, vec![cursor(1, 2, 3, 4)]),
        vec![shown_at(1, Some((1, 2, 3, 4)))]
    );
    assert_eq!(
        commit_ti(&mut relay, A, vec![cursor(1, 2, -3, 4)]),
        vec![shown_at(1, None)]
    );
}

#[test]
fn no_done_goes_out_without_a_change() {
    let mut relay = typing_in_gtk();
    assert_eq!(
        commit_ti(&mut relay, A, vec![surrounding("abc", 3)]),
        vec![],
        "the same state again"
    );
    assert_eq!(commit_ti(&mut relay, A, vec![]), vec![]);
    assert_eq!(
        commit_ti(&mut relay, A, vec![cursor(5, 5, 1, 12)]),
        vec![shown_at(1, Some((5, 5, 1, 12)))],
        "the cursor rectangle moves the popup only"
    );
    assert_eq!(
        commit_ti(&mut relay, A, vec![surrounding("abcd", 4)]),
        vec![
            told_surrounding("abcd", 4),
            to_im(InputMethodEvent::TextChangeCause(ChangeCause::InputMethod)),
            to_im(InputMethodEvent::Done),
        ]
    );

    assert_eq!(commit_im(&mut relay, vec![], 2), vec![], "nothing to apply");
    assert_eq!(
        commit_im(&mut relay, vec![set_preedit("か")], 2),
        vec![
            preedit(A, "か"),
            to_ti(A, TextInputEvent::Done { serial: 5 })
        ]
    );
    assert_eq!(
        commit_im(&mut relay, vec![set_preedit("か"), commit("")], 2),
        vec![],
        "the same preedit and nothing to commit"
    );
    assert_eq!(
        commit_im(&mut relay, vec![], 2),
        vec![
            to_ti(A, TextInputEvent::PreeditString(Preedit::default())),
            to_ti(A, TextInputEvent::Done { serial: 5 })
        ],
        "a commit without a preedit clears the shown one"
    );
}

#[test]
fn a_commit_carries_the_preedit_again_and_applies_in_order() {
    let mut relay = typing_in_gtk();
    commit_im(&mut relay, vec![set_preedit("かんじ")], 1);
    // An input method that commits a candidate and composes on keeps its preedit in every
    // commit, since a `done` clears the text input's.
    assert_eq!(
        commit_im(
            &mut relay,
            vec![
                InputMethodRequest::DeleteSurroundingText {
                    before: 3,
                    after: 0
                },
                commit("漢字"),
                set_preedit("かんじ"),
            ],
            1
        ),
        vec![
            to_ti(
                A,
                TextInputEvent::DeleteSurroundingText {
                    before: 3,
                    after: 0
                }
            ),
            commit_string(A, "漢字"),
            preedit(A, "かんじ"),
            to_ti(A, TextInputEvent::Done { serial: 1 }),
        ]
    );
}

#[test]
fn the_text_change_cause_lasts_one_commit() {
    let mut relay = typing_in_gtk();
    assert_eq!(
        commit_ti(
            &mut relay,
            A,
            vec![
                TextInputRequest::SetTextChangeCause(ChangeCause::Other),
                surrounding("abc!", 4)
            ]
        ),
        vec![
            told_surrounding("abc!", 4),
            to_im(InputMethodEvent::TextChangeCause(ChangeCause::Other)),
            to_im(InputMethodEvent::Done),
        ]
    );
    assert_eq!(
        commit_ti(&mut relay, A, vec![surrounding("abc!?", 5)]),
        vec![
            told_surrounding("abc!?", 5),
            to_im(InputMethodEvent::TextChangeCause(ChangeCause::InputMethod)),
            to_im(InputMethodEvent::Done),
        ]
    );
}

/// Chromium enables its text input before the `enter` reaches it, and does not enable it
/// again when the focus comes back (sway#8276).
#[test]
fn chromium_enables_before_enter_and_not_again_when_the_focus_returns() {
    let mut relay = TestRelay::default();
    relay.handle(RelayEvent::InputMethodCreated(IM));
    relay.handle(focus(GTK, 1));
    relay.handle(text_input(B, CHROMIUM));
    assert_eq!(
        commit_ti(
            &mut relay,
            B,
            vec![
                TextInputRequest::Enable,
                surrounding("url", 3),
                cursor(40, 8, 1, 18)
            ]
        ),
        vec![],
        "kept until the focus comes"
    );

    let activation = |surface| {
        vec![
            to_ti(B, TextInputEvent::Enter(surface)),
            to_im(InputMethodEvent::Activate),
            told_surrounding("url", 3),
            to_im(InputMethodEvent::TextChangeCause(ChangeCause::InputMethod)),
            to_im(InputMethodEvent::Done),
            shown_at(surface, Some((40, 8, 1, 18))),
        ]
    };
    assert_eq!(relay.handle(focus(CHROMIUM, 2)), activation(2));
    assert_eq!(
        relay.handle(focus(GTK, 1)),
        vec![
            to_ti(B, TextInputEvent::Leave(2)),
            to_im(InputMethodEvent::Deactivate),
            to_im(InputMethodEvent::Done),
            hidden(),
        ]
    );
    assert_eq!(relay.handle(focus(CHROMIUM, 2)), activation(2));
    // Dones: 1 activate, 2 deactivate, 3 activate.
    assert_eq!(
        commit_im(&mut relay, vec![set_preedit("に")], 3),
        vec![
            preedit(B, "に"),
            to_ti(B, TextInputEvent::Done { serial: 1 })
        ],
        "the serial counts the commit made before the enter"
    );
}

#[test]
fn chromium_enabling_in_the_batch_that_makes_its_text_input_is_taken() {
    let mut relay = TestRelay::default();
    relay.handle(RelayEvent::InputMethodCreated(IM));
    relay.handle(focus(CHROMIUM, 2));
    assert_eq!(
        relay.handle(text_input(B, CHROMIUM)),
        vec![to_ti(B, TextInputEvent::Enter(2))]
    );
    assert_eq!(
        commit_ti(&mut relay, B, vec![TextInputRequest::Enable]),
        vec![
            to_im(InputMethodEvent::Activate),
            to_im(InputMethodEvent::TextChangeCause(ChangeCause::InputMethod)),
            to_im(InputMethodEvent::Done),
            shown_at(2, None),
        ]
    );
}

#[test]
fn enabling_the_active_text_input_again_updates_its_state_only() {
    let mut relay = typing_in_gtk();
    commit_im(&mut relay, vec![set_preedit("か")], 1);
    // GTK enables again on a click in the same entry.
    assert_eq!(
        commit_ti(
            &mut relay,
            A,
            vec![TextInputRequest::Enable, surrounding("abc", 1)]
        ),
        vec![
            told_surrounding("abc", 1),
            to_im(InputMethodEvent::TextChangeCause(ChangeCause::InputMethod)),
            to_im(InputMethodEvent::Done),
        ]
    );
    assert_eq!(
        commit_im(&mut relay, vec![set_preedit("か")], 2),
        vec![
            preedit(A, "か"),
            to_ti(A, TextInputEvent::Done { serial: 2 })
        ],
        "enable cleared the preedit the text input showed"
    );
}

#[test]
fn enable_resets_the_state_of_the_text_input() {
    let mut relay = typing_in_gtk();
    commit_ti(
        &mut relay,
        A,
        vec![
            TextInputRequest::SetContentType(ContentType {
                hint: 0x40,
                purpose: 8,
            }),
            cursor(1, 2, 3, 4),
        ],
    );
    assert_eq!(
        commit_ti(
            &mut relay,
            A,
            vec![surrounding("left", 0), TextInputRequest::Enable]
        ),
        vec![
            to_im(InputMethodEvent::TextChangeCause(ChangeCause::InputMethod)),
            to_im(InputMethodEvent::Done),
            shown_at(1, None),
        ],
        "neither the content type nor the cursor nor the text sent before enable"
    );
}

#[test]
fn moving_the_focus_between_surfaces_of_a_client_activates_again() {
    let mut relay = typing_in_gtk();
    assert_eq!(
        relay.handle(focus(GTK, 3)),
        vec![
            to_ti(A, TextInputEvent::Leave(1)),
            to_ti(A, TextInputEvent::Enter(3)),
            to_im(InputMethodEvent::Deactivate),
            to_im(InputMethodEvent::Done),
            to_im(InputMethodEvent::Activate),
            told_surrounding("abc", 3),
            to_im(InputMethodEvent::TextChangeCause(ChangeCause::InputMethod)),
            to_im(InputMethodEvent::Done),
            shown_at(3, None),
        ]
    );
    assert_eq!(relay.handle(focus(GTK, 3)), vec![], "the same focus again");
}

#[test]
fn only_one_focused_text_input_is_enabled() {
    let mut relay = typing_in_gtk();
    relay.handle(text_input(B, GTK));
    assert_eq!(
        commit_ti(
            &mut relay,
            B,
            vec![TextInputRequest::Enable, surrounding("zzz", 0)]
        ),
        vec![],
        "A is enabled: B's enable is ignored"
    );
    assert_eq!(
        commit_ti(&mut relay, A, vec![TextInputRequest::Disable]),
        vec![
            to_im(InputMethodEvent::Deactivate),
            to_im(InputMethodEvent::Done),
            hidden(),
        ],
        "and B did not become enabled"
    );
}

#[test]
fn a_destroyed_text_input_deactivates_the_input_method() {
    let mut relay = typing_in_gtk();
    assert_eq!(
        relay.handle(RelayEvent::TextInputDestroyed(A)),
        vec![
            to_im(InputMethodEvent::Deactivate),
            to_im(InputMethodEvent::Done),
            hidden(),
        ]
    );
    assert_eq!(
        commit_im(&mut relay, vec![commit("x")], 2),
        vec![],
        "nothing is active"
    );
}

#[test]
fn the_screen_lock_deactivates_the_input_method() {
    let mut relay = typing_in_gtk();
    assert_eq!(
        relay.handle(RelayEvent::Focus(None)),
        vec![
            to_ti(A, TextInputEvent::Leave(1)),
            to_im(InputMethodEvent::Deactivate),
            to_im(InputMethodEvent::Done),
            hidden(),
        ]
    );
    assert!(!relay.im_active());
}

#[test]
fn the_done_serial_counts_every_commit_of_the_text_input() {
    let mut relay = TestRelay::default();
    relay.handle(RelayEvent::InputMethodCreated(IM));
    relay.handle(text_input(A, GTK));
    commit_ti(&mut relay, A, vec![TextInputRequest::Disable]);
    relay.handle(focus(GTK, 1));
    commit_ti(&mut relay, A, vec![TextInputRequest::Enable]);
    commit_ti(&mut relay, A, vec![]);
    assert_eq!(
        commit_im(&mut relay, vec![commit("a")], 1),
        vec![
            commit_string(A, "a"),
            to_ti(A, TextInputEvent::Done { serial: 3 })
        ]
    );
}

#[test]
fn text_over_4000_bytes_is_refused() {
    let mut relay = typing_in_gtk();
    let refused_ti = |bytes| RelayAction::Refused {
        from: Sender::TextInput(A),
        error: TextError::TooLong { bytes },
    };

    let longest = "a".repeat(MAX_TEXT_BYTES);
    assert_eq!(
        commit_ti(&mut relay, A, vec![surrounding(&longest, 0)]),
        vec![
            told_surrounding(&longest, 0),
            to_im(InputMethodEvent::TextChangeCause(ChangeCause::InputMethod)),
            to_im(InputMethodEvent::Done),
        ]
    );
    assert_eq!(
        relay.handle(ti(A, surrounding(&"あ".repeat(1334), 0))),
        vec![refused_ti(4002)]
    );
    assert_eq!(
        relay.handle(ti(A, TextInputRequest::Commit)),
        vec![
            to_im(InputMethodEvent::TextChangeCause(ChangeCause::InputMethod)),
            to_im(InputMethodEvent::Done),
        ],
        "the input method no longer knows the text rather than knowing an old one"
    );
    assert_eq!(
        relay.handle(ti(A, surrounding("日本語", 1))),
        vec![RelayAction::Refused {
            from: Sender::TextInput(A),
            error: TextError::BadOffset { offset: 1 },
        }]
    );

    let refused_im = |bytes| RelayAction::Refused {
        from: Sender::InputMethod(IM),
        error: TextError::TooLong { bytes },
    };
    assert_eq!(
        relay.handle(im(commit(&"a".repeat(4001)))),
        vec![refused_im(4001)]
    );
    assert_eq!(
        relay.handle(im(set_preedit(&"か".repeat(1334)))),
        vec![refused_im(4002)]
    );
    assert_eq!(
        relay.handle(im(InputMethodRequest::Commit { serial: 3 })),
        vec![],
        "nothing left to apply"
    );
    assert_eq!(
        commit_im(&mut relay, vec![commit(&longest)], 3),
        vec![
            commit_string(A, &longest),
            to_ti(A, TextInputEvent::Done { serial: 3 })
        ]
    );
}
