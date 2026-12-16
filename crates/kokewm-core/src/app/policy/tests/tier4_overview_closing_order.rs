// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: a declared mode of windows that closes after its motion keeps its items in their order
//! from its choice or cancel to the end of its close (judgment-log 142, K2; the plans' T2.2–
//! T2.9): the policy's raise of the window chosen, a raise during a cancelled closing and a
//! window that maps then restack the windows, not the cards; a window that goes drops out;
//! INDEX, CHOICE and COUNT hold still. Its turn-back and the next open gather the stack
//! again. A drag held across the choice moves the choice no more. The host is the test's; the
//! overview's clock is pinned (`Pin`), KO's sample's mode 3 the mode of windows (three
//! windows `c, b, a`, front to back, `c` focused).

use koke_policy::contract::ui::UiAnimation;
use koke_policy::contract::{
    Command, DeclareOverview, OverviewPaging, OverviewSnap, OverviewTrigger, Reply,
};
use koke_time::{Clock as _, MonoTime};

use super::tier4_overview_closing_keys::{activate, alt_tab_open, at, stack, three};
use super::tier4_overview_open::Open;
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::overview::modes::{ItemId, sample};
use crate::app::overview::{Closing, Phase};
use crate::app::policy::bridge::{policy_window, window};
use crate::testkit::client::ShmContents;
use crate::testkit::fake_policy::FakePolicy;
use crate::testkit::input_codes::{BTN_LEFT, KEY_ESC, KEY_LEFTALT, KEY_TAB};
use crate::wm::WindowId;

/// The open mode's items (their windows) in the frame drawn for `t`, and its choice then.
fn drawn(o: &mut Open, t: MonoTime) -> (Vec<WindowId>, Option<usize>) {
    o.frame(t);
    let output = o.fixture().output_id();
    let open = (o.fixture().state().open_declared(output)).expect("a declared mode drawn");
    let items = (open.frame.as_ref().expect("a frame").items.iter())
        .map(|item| match item.id {
            ItemId::Window(w) => window(w),
            other => panic!("a window item: {other:?}"),
        })
        .collect();
    (items, o.choice())
}

/// The three windows, front to back (`c, b, a`).
fn three_windows(o: &Open) -> [WindowId; 3] {
    let [c, b, a] = stack(o)[..] else {
        panic!("three windows");
    };
    [c, b, a]
}

/// Unmaps window `gone` and lets the fixture take it.
fn unmap(o: &mut Open, gone: WindowId) {
    let toplevel = (o.windows.iter())
        .find(|(id, _)| *id == gone)
        .map(|(_, t)| *t)
        .expect("its toplevel");
    o.client.unmap(toplevel).expect("unmapped");
    o.hosted
        .fixture
        .roundtrip(&mut o.client)
        .expect("a roundtrip");
}

/// T2.2: Alt+Tab chooses `b`; once the host allowed (the stack `b, c, a`), every frame of the
/// closing has the items in their order at the choice and the choice on `b`; after the close,
/// Alt+Tab gathers the stack again.
#[test]
fn the_items_keep_their_order_from_the_choice_through_the_close() {
    let mut o = three(sample::modes());
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let [c, b, a] = three_windows(&o);
    alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    let (chosen, request) = activate(&mut o);
    assert_eq!(chosen, b);
    pin.set(at(start, 620));
    o.hosted.answer(&request, Reply::Allow(true));
    assert_eq!(stack(&o), [b, c, a], "the raise");
    for ms in [620, 660, 700] {
        assert_eq!(o.phase(), Phase::Closing(Closing::Chosen), "at {ms} ms");
        assert_eq!(
            drawn(&mut o, at(start, ms)),
            (vec![c, b, a], Some(1)),
            "at {ms} ms"
        );
    }
    o.step(at(start, 9000));
    assert_eq!(o.phase(), Phase::Inactive);

    pin.set(at(start, 10_000));
    o.alt_and(KEY_TAB);
    assert_eq!(
        drawn(&mut o, at(start, 10_016)).0,
        [b, c, a],
        "the stack again at the next open"
    );
    o.fixture().key(KEY_LEFTALT, false);
}

/// T2.3: a quick tap (Alt let go before OPEN reached 1, the host answering at once) keeps the
/// order too.
#[test]
fn a_quick_tap_keeps_the_order_too() {
    let mut o = three(sample::modes());
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let [c, b, a] = three_windows(&o);
    o.alt_and(KEY_TAB);
    pin.set(at(start, 30));
    o.fixture().key(KEY_LEFTALT, false);
    let (chosen, request) = activate(&mut o);
    assert_eq!(chosen, b);
    o.hosted.answer(&request, Reply::Allow(true));
    assert_eq!(stack(&o), [b, c, a], "the raise");
    for ms in [31, 45, 60] {
        assert_eq!(o.phase(), Phase::Closing(Closing::Chosen), "at {ms} ms");
        assert_eq!(
            drawn(&mut o, at(start, ms)),
            (vec![c, b, a], Some(1)),
            "at {ms} ms"
        );
    }
}

/// T2.4: during the closing after the raise, a window that goes drops out of the kept order
/// (COUNT one less, the choice still on `b`) and one that maps is not added.
#[test]
fn a_window_that_goes_during_the_close_drops_out_of_the_kept_order() {
    let mut o = three(sample::modes());
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let [c, b, a] = three_windows(&o);
    alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    let (_, request) = activate(&mut o);
    pin.set(at(start, 620));
    o.hosted.answer(&request, Reply::Allow(true));
    assert_eq!(drawn(&mut o, at(start, 630)), (vec![c, b, a], Some(1)));
    unmap(&mut o, a);
    assert_eq!(
        drawn(&mut o, at(start, 640)),
        (vec![c, b], Some(1)),
        "a gone"
    );
    let _ = o.hosted.map_placed(&mut o.client, 700.0, 100.0);
    assert_eq!(stack(&o).len(), 3, "a new window");
    assert_eq!(
        drawn(&mut o, at(start, 650)),
        (vec![c, b], Some(1)),
        "the new window not added"
    );
    unmap(&mut o, c);
    assert_eq!(
        drawn(&mut o, at(start, 660)),
        (vec![b], Some(0)),
        "c gone: the choice stays on b"
    );
    assert_eq!(o.phase(), Phase::Closing(Closing::Chosen));
}

/// What a frame hands the programs of a window item: its window, INDEX, and ITEM_LEFT,
/// ITEM_TOP, ITEM_RIGHT and ITEM_BOTTOM.
type ItemReads = (WindowId, f64, [f64; 4]);

/// What the open mode's frame for `t` hands its programs (that frame drawn first): CHOICE,
/// COUNT, and each item's [`ItemReads`].
fn reads(o: &mut Open, t: MonoTime) -> (f64, usize, Vec<ItemReads>) {
    o.frame(t);
    let output = o.fixture().output_id();
    let reads = (o.fixture().state().declared_frame_reads(output, t)).expect("a mode drawn");
    let items = (reads.items.into_iter())
        .map(|(item, index, edges)| match item {
            ItemId::Window(w) => (window(w), index, edges),
            other => panic!("a window item: {other:?}"),
        })
        .collect();
    (reads.choice, reads.count, items)
}

/// Window `id`'s edges on the fixture's output, and its INDEX `index`: what ITEM_LEFT,
/// ITEM_TOP, ITEM_RIGHT, ITEM_BOTTOM and INDEX read of it.
fn read_of(o: &Open, id: WindowId, index: f64) -> ItemReads {
    let state = o.hosted.fixture.state();
    let output = state.output_frame(o.hosted.fixture.output_id());
    let origin = output.expect("the output").logical_rect().to_f64();
    let rect = state.windows().rect(id).expect("placed");
    let (x, y) = (rect.left() - origin.left(), rect.top() - origin.top());
    (id, index, [x, y, x + rect.width(), y + rect.height()])
}

/// T2.4 (ii) (M8 R2 F1-10 (a)): what the frames hand the mode's programs follows the kept
/// order: after the raise (the stack `b, c, a`) INDEX 0, 1, 2 for `c, b, a`, CHOICE 1 and COUNT
/// 3, each item's four edges its own window's (W8-R2#12: `a` of another height); once `c`
/// goes, `b`'s INDEX and CHOICE are 0 and COUNT is 2.
#[test]
fn the_frames_hand_the_programs_the_kept_order() {
    let mut o = three(sample::modes());
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let [c, b, a] = three_windows(&o);
    let ta = (o.windows.iter())
        .find(|(id, _)| *id == a)
        .map(|(_, t)| *t)
        .expect("a's toplevel");
    let taller = ShmContents::Sparse {
        width: 64,
        height: 96,
        stride: 64 * 4,
    };
    o.client.attach_shm(ta, taller).expect("attached");
    o.hosted
        .fixture
        .roundtrip(&mut o.client)
        .expect("a roundtrip");
    let height = |o: &Open, id| (o.hosted.fixture.state().windows().rect(id)).map(|r| r.height());
    assert_ne!(height(&o, a), height(&o, b), "a of another height");
    alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    let (_, request) = activate(&mut o);
    pin.set(at(start, 620));
    o.hosted.answer(&request, Reply::Allow(true));
    assert_eq!(stack(&o), [b, c, a], "the raise");
    let (choice, count, items) = reads(&mut o, at(start, 630));
    assert_eq!((choice, count), (1.0, 3));
    let kept = vec![
        read_of(&o, c, 0.0),
        read_of(&o, b, 1.0),
        read_of(&o, a, 2.0),
    ];
    assert_eq!(items, kept);
    unmap(&mut o, c);
    let (choice, count, items) = reads(&mut o, at(start, 640));
    assert_eq!((choice, count), (0.0, 2), "c gone");
    assert_eq!(items, [read_of(&o, b, 0.0), read_of(&o, a, 1.0)]);
}

/// T2.5: Alt+Tab during the closing turns it back with its items gathered in the stack's order
/// again (`b, c, a`), the choice on the one after `b`. A pin (the stub keeps no order): red by
/// the mutation "the turn-back keeps the kept order".
#[test]
fn the_turn_back_gathers_the_stack_again() {
    let mut o = three(sample::modes());
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let [c, b, a] = three_windows(&o);
    alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    let (_, request) = activate(&mut o);
    pin.set(at(start, 650));
    o.hosted.answer(&request, Reply::Allow(true));
    o.frame(at(start, 660));
    pin.set(at(start, 700));
    o.alt_and(KEY_TAB);
    assert_eq!(o.phase(), Phase::Opening, "turned back");
    assert_eq!(drawn(&mut o, at(start, 710)), (vec![b, c, a], Some(1)));
    o.fixture().key(KEY_LEFTALT, false);
    assert_eq!(activate(&mut o).0, c);
}

/// T2.6 (m8): Escape after a step: the choice goes back to the window chosen at the open
/// (`c`), on the kept order, through the closing. A pin: red by the mutation "a cancel leaves
/// the choice where it is".
#[test]
fn escape_s_choice_goes_back_on_the_kept_order() {
    let mut o = three(sample::modes());
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let [c, b, a] = three_windows(&o);
    alt_tab_open(&mut o, &pin, start);
    assert_eq!(o.choice(), Some(1), "on b");
    o.fixture().key_combo(&[KEY_ESC]);
    assert_eq!(o.phase(), Phase::Closing(Closing::Cancelled));
    for ms in [610, 650] {
        assert_eq!(
            drawn(&mut o, at(start, ms)),
            (vec![c, b, a], Some(0)),
            "at {ms} ms"
        );
    }
}

/// T2.7 (finding 5): a raise during a cancelled closing (the host's, as a binding's would be)
/// restacks the windows, not the cards: the order and the choice (back on `c`) hold.
#[test]
fn a_raise_during_a_cancelled_close_does_not_re_slot() {
    let mut o = three(sample::modes());
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let [c, b, a] = three_windows(&o);
    alt_tab_open(&mut o, &pin, start);
    o.fixture().key_combo(&[KEY_ESC]);
    assert_eq!(o.phase(), Phase::Closing(Closing::Cancelled));
    pin.set(at(start, 620));
    o.hosted.send(vec![Command::Raise {
        id: policy_window(a),
    }]);
    assert_eq!(stack(&o), [a, c, b], "the raise");
    for ms in [630, 660] {
        assert_eq!(
            drawn(&mut o, at(start, ms)),
            (vec![c, b, a], Some(0)),
            "at {ms} ms"
        );
    }
}

/// T2.8 (m1): a choice the fallback answers within its Ask (the host's connection closed)
/// keeps its order: the order is kept before the Ask.
#[test]
fn a_choice_the_fallback_answers_at_once_keeps_its_order() {
    let mut o = three(sample::modes());
    let (_ours, host) = FakePolicy::pair().expect("a socket pair");
    drop(std::mem::replace(&mut o.hosted.host, host));
    assert!(!o.hosted.readable());
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let [c, b, a] = three_windows(&o);
    alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    assert_eq!(
        stack(&o),
        [b, c, a],
        "the fallback allowed it within the Ask"
    );
    assert_eq!(o.phase(), Phase::Closing(Closing::Chosen));
    assert_eq!(drawn(&mut o, at(start, 610)), (vec![c, b, a], Some(1)));
}

/// Mode 3 with a paging drag (three pages of 220 px, snapped at once) and no click, among the
/// sample's other modes: a press anywhere starts the drag.
fn mode_3_paging() -> Vec<DeclareOverview> {
    let mut modes = sample::modes();
    let three = (modes.iter_mut()).find(|m| m.id.0 == 3).expect("mode 3");
    let body = three.body.as_mut().expect("a body");
    body.inputs.retain(|i| i.on != OverviewTrigger::Click(0));
    let drag = body.drag.as_mut().expect("a drag");
    drag.snap_to = Some(OverviewSnap::Pages(OverviewPaging {
        period: 660.0,
        reversed: false,
    }));
    drag.snap_animation = Some(UiAnimation::None);
    drag.snap_animation_from_config = None;
    modes
}

/// T2.9 (m9): a drag held across the choice (Alt let go while the button is down, a page
/// dragged from the output's middle) chooses nothing when it is let go during the closing:
/// the choice stays on `b`.
#[test]
fn a_drag_held_across_the_choice_does_not_move_it() {
    let mut o = three(mode_3_paging());
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let [_c, b, _a] = three_windows(&o);
    o.fixture().pointer_at(800.0, 400.0);
    alt_tab_open(&mut o, &pin, start);
    o.fixture().button(BTN_LEFT, true);
    o.fixture().pointer_by(-220.0, 0.0);
    o.fixture().key(KEY_LEFTALT, false);
    let (chosen, request) = activate(&mut o);
    assert_eq!(chosen, b);
    o.hosted.answer(&request, Reply::Allow(true));
    o.fixture().button(BTN_LEFT, false);
    assert_eq!(o.phase(), Phase::Closing(Closing::Chosen));
    let (items, choice) = drawn(&mut o, at(start, 620));
    assert_eq!(
        choice.map(|k| items[k]),
        Some(b),
        "the choice stays on b: {items:?} {choice:?}"
    );
}

/// T2.10 (judgment-log 142.10; part 1's F4): a turn-back starts its drag as an open does: a page
/// dragged before the choice leaves DRAG_X at 0 and no snap running once Alt+Tab turns the
/// closing back (its paging is from the new choice at the open), so that the turned-back frame
/// is not off by the old page.
#[test]
fn a_turn_back_starts_its_drag_as_an_open() {
    let mut o = three(mode_3_paging());
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    o.fixture().pointer_at(800.0, 400.0);
    alt_tab_open(&mut o, &pin, start);
    o.fixture().button(BTN_LEFT, true);
    o.fixture().pointer_by(-220.0, 0.0);
    o.fixture().button(BTN_LEFT, false);
    let output = o.fixture().output_id();
    let dragged = |o: &Open, t: MonoTime| {
        let open = (o.hosted.fixture.state().open_declared(output)).expect("open");
        open.state_at(t).drag_x
    };
    assert!(dragged(&o, at(start, 610)) != 0.0, "a page dragged");
    o.fixture().key(KEY_LEFTALT, false);
    let (_, request) = activate(&mut o);
    pin.set(at(start, 650));
    o.hosted.answer(&request, Reply::Allow(true));
    o.frame(at(start, 660));
    pin.set(at(start, 700));
    o.alt_and(KEY_TAB);
    assert_eq!(o.phase(), Phase::Opening, "turned back");
    assert_eq!(dragged(&o, at(start, 710)), 0.0, "DRAG_X as at an open");
}
