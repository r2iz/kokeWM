// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: a declared mode of windows that closes after its motion gives the keyboard back before
//! its closing ends (judgment-log 142, K1; the plans' T1.5–T1.16): at a cancel at once, at the
//! policy's answer to a choice (the keys typed meanwhile wait for it and then go to the window
//! chosen, in order), at the refusal, at the answer's deadline, and when the chosen window
//! goes. Its pointer stays the mode's until the closing ends. Its opening key during the
//! closing turns the same open back; another opening ends the closing at once, unless that
//! mode could not open now. The group modes and the modes that close at once keep their input
//! rules, and every switcher's pick holds the keys until its answer. The host is the test's;
//! the overview's clock is pinned (`Pin`), KO's sample's mode 3 the mode of windows.

use std::time::Duration;

use koke_policy::contract::{
    Command, GroupId as PolicyGroupId, OverviewAction, OverviewClosing, OverviewCommandKind,
    OverviewTrigger, Reply, RequestKind,
};
use koke_time::{Clock as _, MonoTime};

use super::tier4_overview_open::{Open, mode};
use crate::app::activation::Outcome;
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::overview::modes::sample;
use crate::app::overview::{Closing, Mode, Phase};
use crate::app::policy::bridge::{policy_window, window};
use crate::testkit::client::{ClientToplevel, SeatEvent, TokenSpec};
use crate::testkit::fake_policy::FakePolicy;
use crate::testkit::input_codes::{
    BTN_LEFT, KEY_A, KEY_B, KEY_E, KEY_ENTER, KEY_ESC, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA,
    KEY_LEFTSHIFT, KEY_RIGHT, KEY_TAB,
};
use crate::wm::WindowId;

/// xkb's mask of Shift in `wl_keyboard.modifiers`.
const SHIFT_MASK: u32 = 1;

/// `ms` after `start`.
pub(super) fn at(start: MonoTime, ms: u64) -> MonoTime {
    start
        .checked_add(Duration::from_millis(ms))
        .expect("a time")
}

/// The seat's events the harness's client got since the last call.
fn seat(o: &mut Open) -> Vec<SeatEvent> {
    o.hosted
        .fixture
        .roundtrip(&mut o.client)
        .expect("a roundtrip");
    o.client.take_seat_events()
}

/// The keyboard's enters among `events`, by surface.
fn enters(events: &[SeatEvent]) -> Vec<Option<ClientToplevel>> {
    (events.iter())
        .filter_map(|e| match e {
            SeatEvent::KeyboardEnter { surface, .. } => Some(*surface),
            _ => None,
        })
        .collect()
}

/// The keyboard's enters among `events`, by surface, each with the keys it says are held.
fn entered(events: &[SeatEvent]) -> Vec<(Option<ClientToplevel>, Vec<u32>)> {
    (events.iter())
        .filter_map(|e| match e {
            SeatEvent::KeyboardEnter { surface, keys } => Some((*surface, keys.clone())),
            _ => None,
        })
        .collect()
}

/// The pointer's enters among `events`, by surface.
fn pointer_enters(events: &[SeatEvent]) -> Vec<Option<ClientToplevel>> {
    (events.iter())
        .filter_map(|e| match e {
            SeatEvent::PointerEnter { surface, .. } => Some(*surface),
            _ => None,
        })
        .collect()
}

/// The keyboard's leaves among `events`, by surface.
fn leaves(events: &[SeatEvent]) -> Vec<Option<ClientToplevel>> {
    (events.iter())
        .filter_map(|e| match e {
            SeatEvent::KeyboardLeave { surface } => Some(*surface),
            _ => None,
        })
        .collect()
}

/// The keys among `events`, in order.
fn keys(events: &[SeatEvent]) -> Vec<(u32, bool)> {
    (events.iter())
        .filter_map(|e| match *e {
            SeatEvent::Key { key, pressed } => Some((key, pressed)),
            _ => None,
        })
        .collect()
}

/// The pointer's enters and buttons among `events`.
fn pointer(events: &[SeatEvent]) -> Vec<SeatEvent> {
    (events.iter())
        .filter(|e| matches!(e, SeatEvent::PointerEnter { .. } | SeatEvent::Button { .. }))
        .cloned()
        .collect()
}

/// A press and a release of `key`.
fn typed(key: u32) -> Vec<(u32, bool)> {
    vec![(key, true), (key, false)]
}

/// The toplevel of window `id`.
fn toplevel(o: &Open, id: WindowId) -> ClientToplevel {
    (o.windows.iter())
        .find(|(w, _)| *w == id)
        .map(|(_, t)| *t)
        .expect("a window of the harness")
}

/// The windows front to back.
pub(super) fn stack(o: &Open) -> Vec<WindowId> {
    o.hosted.fixture.state().windows().world().stack.clone()
}

fn focus(o: &Open) -> Option<WindowId> {
    o.hosted.fixture.state().windows().focus()
}

fn owns_keyboard(o: &Open) -> bool {
    o.hosted.fixture.state().overview_owns_keyboard()
}

fn owns_pointer(o: &Open) -> bool {
    o.hosted.fixture.state().overview_owns_pointer()
}

/// The harness with a third window, `c` at (600, 350) under the cards' row, and every window in
/// group 1 (shown), `c` focused on top: the stack is `c, b, a`.
pub(super) fn three(modes: Vec<koke_policy::contract::DeclareOverview>) -> Open {
    let mut o = Open::with(modes, false);
    let c = o.hosted.map_placed(&mut o.client, 600.0, 350.0);
    let id = (o.hosted.fixture.state().windows().iter())
        .map(|(id, _)| id)
        .find(|id| o.windows.iter().all(|(w, _)| w != id))
        .expect("a new window");
    o.windows.push((id, c));
    let b = o.windows[1].0;
    o.hosted.send(vec![
        Command::SetGroup {
            id: policy_window(b),
            group: Some(PolicyGroupId(1)),
        },
        Command::SetGroup {
            id: policy_window(id),
            group: Some(PolicyGroupId(1)),
        },
    ]);
    o.hosted
        .fixture
        .roundtrip(&mut o.client)
        .expect("a roundtrip");
    o.hosted.host.pending();
    o
}

/// The window the next `Activate` request asks for, and the request.
pub(super) fn activate(o: &mut Open) -> (WindowId, koke_policy::contract::Request) {
    let request = o.request();
    let RequestKind::Activate { id, .. } = request.kind else {
        panic!("an activation: {request:?}");
    };
    (window(id), request)
}

/// The OPEN of the open declared mode at `t`.
fn open_at(o: &Open, t: MonoTime) -> f64 {
    let output = o.hosted.fixture.output_id();
    let open = o.hosted.fixture.state().open_declared(output);
    open.expect("a declared mode open").state_at(t).open
}

/// Alt+Tab at `start` with the clock pinned there, the mode let open 600 ms (OPEN about 1),
/// a frame drawn, and the seat's events so far taken; the window focused before.
pub(super) fn alt_tab_open(o: &mut Open, pin: &Pin, start: MonoTime) -> WindowId {
    let before = focus(o).expect("a focus");
    o.alt_and(KEY_TAB);
    pin.set(at(start, 600));
    o.frame(at(start, 600));
    let _ = seat(o);
    before
}

/// T1.5 (M5, M1): Alt+Tab, then Alt up: the activation is asked and the mode still has the
/// keyboard; a key typed then waits. The host allows: the chosen window gets the keyboard
/// (one enter, with no key held, and the window focused before none and no leave), then the
/// key, while the closing still draws mode 3's nodes; its end sends no second enter.
#[test]
fn a_held_window_mode_gives_the_keys_back_at_the_answer_to_its_choice() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let before = alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    let (chosen, request) = activate(&mut o);
    assert_ne!(chosen, before);
    assert_eq!(o.phase(), Phase::Closing(Closing::Chosen));
    assert!(owns_keyboard(&o), "the keyboard until the answer");
    o.fixture().key_combo(&[KEY_A]);
    let waiting = seat(&mut o);
    assert_eq!(keys(&waiting), [], "the key waits for the answer");
    assert_eq!(enters(&waiting), []);

    pin.set(at(start, 620));
    o.hosted.answer(&request, Reply::Allow(true));
    let answered = seat(&mut o);
    assert!(!owns_keyboard(&o), "the keyboard is back at the answer");
    assert!(
        owns_pointer(&o),
        "the pointer stays the mode's while it closes"
    );
    assert_eq!(
        entered(&answered),
        [(Some(toplevel(&o, chosen)), Vec::new())],
        "{answered:?}"
    );
    assert_eq!(leaves(&answered), [], "{answered:?}");
    assert_eq!(
        keys(&answered),
        typed(KEY_A),
        "the key went to the window chosen"
    );
    o.frame(at(start, 630));
    let output = o.fixture().output_id();
    assert_eq!(o.phase(), Phase::Closing(Closing::Chosen));
    let open = o
        .fixture()
        .state()
        .open_declared(output)
        .expect("still drawn");
    assert!(!open.frame.as_ref().expect("a frame").draws().is_empty());

    o.step(at(start, 9000));
    assert_eq!(o.phase(), Phase::Inactive);
    assert!(!owns_pointer(&o));
    let after = seat(&mut o);
    assert_eq!(enters(&after), [], "no second enter at the end");
}

/// W8-R2#6 (F1-3/I1): a client asked for the window the user then picks in Alt+Tab to be
/// activated, and the host refuses the client first: that answer is not the pick's, so the
/// mode stays closing with the keyboard and the key typed meanwhile waits; the pick's own
/// answer then gives the window the keyboard, then the key.
#[test]
fn a_client_activation_answer_does_not_take_the_overviews_pick() {
    let mut o = three(sample::modes());
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let [_c, b, _a] = stack(&o)[..] else {
        panic!("three windows");
    };
    let token = (o.client.request_activation_token(TokenSpec::default())).expect("a request");
    o.hosted
        .fixture
        .roundtrip(&mut o.client)
        .expect("a roundtrip");
    let token = (o.client.activation_token(token))
        .expect("the compositor answered")
        .to_owned();
    let tb = toplevel(&o, b);
    o.client.activate(tb, &token).expect("a request");
    o.hosted
        .fixture
        .roundtrip(&mut o.client)
        .expect("a roundtrip");
    let (asked, by_the_client) = activate(&mut o);
    assert_eq!(asked, b, "the client's request");

    alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    let (chosen, picked) = activate(&mut o);
    assert_eq!(chosen, b);
    assert_eq!(o.phase(), Phase::Closing(Closing::Chosen));
    o.fixture().key_combo(&[KEY_A]);

    pin.set(at(start, 620));
    o.hosted.answer(&by_the_client, Reply::Allow(false));
    assert_eq!(
        o.phase(),
        Phase::Closing(Closing::Chosen),
        "the client's refusal does not turn the pick back"
    );
    assert!(owns_keyboard(&o), "the keyboard until the pick's answer");
    let refused = seat(&mut o);
    assert_eq!(keys(&refused), [], "the key waits: {refused:?}");

    o.hosted.answer(&picked, Reply::Allow(true));
    let answered = seat(&mut o);
    assert_eq!(enters(&answered), [Some(tb)], "{answered:?}");
    assert_eq!(keys(&answered), typed(KEY_A), "{answered:?}");
}

/// T1.6: Escape closes the mode without a choice and gives the keyboard back at once, while
/// its closing draws; a key reaches the window focused before.
#[test]
fn escape_gives_the_keys_back_at_once_while_the_close_draws() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let before = alt_tab_open(&mut o, &pin, start);
    o.fixture().key_combo(&[KEY_ESC]);
    assert_eq!(o.phase(), Phase::Closing(Closing::Cancelled));
    assert!(!owns_keyboard(&o) && owns_pointer(&o));
    assert_eq!(o.requests(), [], "nothing asked");
    o.fixture().key_combo(&[KEY_A]);
    let events = seat(&mut o);
    assert_eq!(enters(&events), [Some(toplevel(&o, before))], "{events:?}");
    assert_eq!(keys(&events), typed(KEY_A));
}

/// T1.7 (i) (M5, QK3): with three windows, Alt+Tab chooses `b`; once the host allowed (the
/// stack `b, c, a`), Alt+Tab during the closing turns the same open back: it opens again with
/// the keyboard, a new instance, its scene and last frame kept, OPEN on from where it was
/// towards 1, and the choice on the window focused before (`c`, after the opening key's
/// step); Alt up asks for it.
#[test]
fn alt_tab_during_the_close_turns_the_same_stack_back() {
    let mut o = three(sample::modes());
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let [c, b, _a] = stack(&o)[..] else {
        panic!("three windows");
    };
    alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    let (chosen, request) = activate(&mut o);
    assert_eq!(chosen, b);
    pin.set(at(start, 650));
    o.hosted.answer(&request, Reply::Allow(true));
    assert_eq!(stack(&o)[..2], [b, c]);
    o.frame(at(start, 660));
    pin.set(at(start, 700));
    turns_back(&mut o, at(start, 700), c);
}

/// T1.7 (ii): an Alt+Tab before the answer waits for it, then turns back as in (i).
#[test]
fn alt_tab_before_the_answer_waits_and_then_turns_back() {
    let mut o = three(sample::modes());
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let [c, b, _a] = stack(&o)[..] else {
        panic!("three windows");
    };
    alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    let (_, request) = activate(&mut o);
    o.frame(at(start, 610));
    pin.set(at(start, 650));
    let instance = o.fixture().state().declared_open_instance();
    let value = open_at(&o, at(start, 650));
    o.alt_and(KEY_TAB);
    assert_eq!(o.phase(), Phase::Closing(Closing::Chosen), "it waits");
    assert_eq!(o.fixture().state().declared_open_instance(), instance);
    o.hosted.answer(&request, Reply::Allow(true));
    assert_eq!(stack(&o)[..2], [b, c]);
    assert_eq!(o.phase(), Phase::Opening, "turned back");
    assert!(owns_keyboard(&o));
    assert!(o.fixture().state().declared_open_instance() > instance);
    assert!(
        (open_at(&o, at(start, 650)) - value).abs() < 1e-9,
        "OPEN on from where it was"
    );
    assert_eq!(open_at(&o, at(start, 9000)), 1.0);
    assert_eq!(o.choice(), Some(1));
    o.fixture().key(KEY_LEFTALT, false);
    assert_eq!(activate(&mut o).0, c);
}

/// What T1.7 (i) checks of a turn-back by Alt+Tab at `t`, `back` the window the choice comes
/// back to.
fn turns_back(o: &mut Open, t: MonoTime, back: WindowId) {
    let output = o.fixture().output_id();
    let instance = o.fixture().state().declared_open_instance();
    let value = open_at(o, t);
    assert!(value > 0.0 && value < 1.0, "it closes: {value}");
    assert_eq!(open_at(o, at(t, 9000)), 0.0);
    o.alt_and(KEY_TAB);
    assert_eq!(o.shown(), Some((Mode::Declared(3), output)));
    assert_eq!(o.phase(), Phase::Opening, "turned back");
    assert!(owns_keyboard(o));
    assert!(o.fixture().state().declared_open_instance() > instance);
    let open = o.fixture().state().open_declared(output).expect("open");
    assert!(open.frame.is_some(), "the same open: its last frame kept");
    assert!(
        (open_at(o, t) - value).abs() < 1e-9,
        "OPEN on from where it was"
    );
    assert_eq!(open_at(o, at(t, 9000)), 1.0, "towards 1");
    assert_eq!(o.choice(), Some(1));
    o.fixture().key(KEY_LEFTALT, false);
    assert_eq!(activate(o).0, back);
}

/// T1.8: Super+E (mode 1, the expo) during mode 3's closing that gave the keyboard back ends
/// it at once and the expo opens.
#[test]
fn another_opening_ends_the_drawn_close_at_once() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    let (_, request) = activate(&mut o);
    o.hosted.answer(&request, Reply::Allow(true));
    assert!(!owns_keyboard(&o));
    super_e(&mut o);
    let output = o.fixture().output_id();
    assert_eq!(o.shown(), Some((Mode::Declared(1), output)));
    assert!(owns_keyboard(&o));
    o.frame(at(start, 700));
    let open = o.fixture().state().open_declared(output).expect("open");
    assert_eq!(open.id.0, 1, "the next frame draws the expo alone");
}

/// T1.8 (m4): an opening of a mode that could not open now (the CPU watch stopped the expo)
/// is swallowed: the closing draws on.
#[test]
fn an_opening_that_could_not_open_leaves_the_close_drawing() {
    let mut o = Open::new();
    o.fixture()
        .state_mut()
        .declared_overviews
        .set_meter(std::rc::Rc::new(super::tier4_overview_open::Ticking::by(
            Duration::from_millis(2),
        )));
    super_e(&mut o);
    o.frame(super::tier4_overview_open::later(16));
    assert_eq!(o.phase(), Phase::Inactive, "the watch stopped the expo");
    o.fixture()
        .state_mut()
        .declared_overviews
        .set_meter(std::rc::Rc::new(super::tier4_overview_open::Ticking::by(
            Duration::ZERO,
        )));
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    alt_tab_open(&mut o, &pin, start);
    o.fixture().key_combo(&[KEY_ESC]);
    assert!(!owns_keyboard(&o));
    // Alt up (to the client now), so that Super+E is the expo's binding.
    o.fixture().key(KEY_LEFTALT, false);
    super_e(&mut o);
    let output = o.fixture().output_id();
    assert_eq!(o.shown(), Some((Mode::Declared(3), output)), "swallowed");
    assert_eq!(o.phase(), Phase::Closing(Closing::Cancelled));
}

/// Super+E, Super let go.
fn super_e(o: &mut Open) {
    o.fixture().key(KEY_LEFTMETA, true);
    o.fixture().key_combo(&[KEY_E]);
    o.fixture().key(KEY_LEFTMETA, false);
}

/// T1.9: the expo (mode 1, a group source closing after its motion and the answer) keeps the
/// keyboard while it closes, after a cancel and after the answer to a choice; mode 4 (at once)
/// is gone at once. A pin: red by the mutation "every closing after its motion lets go".
#[test]
fn group_and_at_once_modes_keep_their_input_rules() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    super_e(&mut o);
    pin.set(at(start, 600));
    o.step(at(start, 600));
    o.fixture().key_combo(&[KEY_ESC]);
    assert_eq!(o.phase(), Phase::Closing(Closing::Cancelled));
    assert!(
        owns_keyboard(&o),
        "the expo keeps the keyboard while it closes"
    );
    o.step(at(start, 9000));
    assert_eq!(o.phase(), Phase::Inactive);

    pin.set(at(start, 10_000));
    super_e(&mut o);
    pin.set(at(start, 10_600));
    o.step(at(start, 10_600));
    o.fixture().key_combo(&[KEY_RIGHT]);
    o.fixture().key_combo(&[KEY_ENTER]);
    let request = o.request();
    assert!(matches!(request.kind, RequestKind::ActivateGroup { .. }));
    o.hosted.answer(
        &request,
        Reply::ActivateGroup(koke_policy::contract::ActivateGroupReply {
            allow: true,
            transition: None,
        }),
    );
    assert!(matches!(o.phase(), Phase::Closing(_)));
    assert!(owns_keyboard(&o), "and after the answer, while it closes");
    o.step(at(start, 19_000));
    assert_eq!(o.phase(), Phase::Inactive);

    pin.set(at(start, 20_000));
    o.alt_and(KEY_ESC);
    let custom = o.customs()[0];
    o.answer(&custom, OverviewCommandKind::Choose);
    assert_eq!(o.phase(), Phase::Inactive, "mode 4 at once");
}

/// T1.17 (judgment-log 142.10; part 1's F5 (a)): the group modes close over their motion
/// before their Ask too: an expo choice the fallback answers within its Ask (the host's
/// connection closed), made once the opening rests (OPEN settled at 1), is still closing at the
/// next frame, OPEN between 0 and 1, and lands on the group chosen (before S2, the answer's
/// step found OPEN at rest and ended the mode at once). A pin: red by the mutation "a group
/// mode asks first and closes after".
#[test]
fn an_expo_choice_the_fallback_answers_at_once_closes_over_its_motion() {
    let mut o = Open::new();
    let (_ours, host) = FakePolicy::pair().expect("a socket pair");
    drop(std::mem::replace(&mut o.hosted.host, host));
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    super_e(&mut o);
    pin.set(at(start, 8000));
    o.step(at(start, 8000));
    let _ = o.frame(at(start, 8000));
    assert_eq!(open_at(&o, at(start, 8000)), 1.0, "the opening rests");
    o.fixture().key_combo(&[KEY_RIGHT]);
    o.fixture().key_combo(&[KEY_ENTER]);
    assert!(
        matches!(o.phase(), Phase::Closing(_)),
        "closing over its motion: {:?}",
        o.phase()
    );
    pin.set(at(start, 8050));
    let _ = o.frame(at(start, 8050));
    let open = open_at(&o, at(start, 8050));
    assert!(open > 0.0 && open < 1.0, "OPEN {open}");
    o.step(at(start, 20_000));
    assert_eq!(o.phase(), Phase::Inactive);
    let output = o.fixture().output_id();
    assert_eq!(
        o.fixture().state().windows().shown_group(output),
        Some(crate::wm::groups::GroupId(2)),
        "on the group chosen"
    );
}

/// T1.18 (judgment-log 142.10; part 1's F5 (b)): a window picked in the expo (a click on it in
/// its tile) that goes before the answer is as refused for the group modes too: the expo
/// closes back (Cancelled) and ends over its motion, not waiting for an answer that never
/// comes. A pin: red by the mutation "a gone window's pick is left unanswered".
#[test]
fn an_expo_window_pick_whose_window_goes_closes_back() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    super_e(&mut o);
    pin.set(at(start, 600));
    let _ = o.frame(at(start, 600));
    let picked = o.windows[0].0;
    let output = o.fixture().output_id();
    let rect = o.fixture().state().windows().rect(picked).expect("placed");
    let on_tile = {
        let open = (o.fixture().state().open_declared(output)).expect("open");
        let node = (open.frame.as_ref().expect("a frame").draws().iter())
            .find(|n| n.item.is_some_and(|(i, _)| i == 0))
            .expect("the first tile");
        let centre = koke_geom::Point::<f64, koke_geom::OutputPhysical>::new(
            rect.left() + rect.width() / 2.0,
            rect.top() + rect.height() / 2.0,
        );
        node.map.map(centre).expect("drawn")
    };
    o.fixture().pointer_at(on_tile.x(), on_tile.y());
    o.fixture().button(BTN_LEFT, true);
    o.fixture().button(BTN_LEFT, false);
    let (chosen, _request) = activate(&mut o);
    assert_eq!(chosen, picked, "the window under the pointer");
    o.client
        .destroy_toplevel(toplevel(&o, picked))
        .expect("destroyed");
    o.hosted
        .fixture
        .roundtrip(&mut o.client)
        .expect("a roundtrip");
    assert_eq!(o.phase(), Phase::Closing(Closing::Cancelled));
    o.step(at(start, 9000));
    assert_eq!(o.phase(), Phase::Inactive, "it closed back");
}

/// Mode 3 with its click `action` for `Click(0)`, among the sample's other modes.
fn mode_3_clicking(action: OverviewAction) -> Vec<koke_policy::contract::DeclareOverview> {
    let mut modes = sample::modes();
    let three = (modes.iter_mut()).find(|m| m.id.0 == 3).expect("mode 3");
    let body = three.body.as_mut().expect("a body");
    let click = (body.inputs.iter_mut())
        .find(|i| i.on == OverviewTrigger::Click(0))
        .expect("its click");
    click.action = Some(action);
    modes
}

/// The middle of window `id`'s frame, which a card covers at the row's middle (`c`).
fn middle(o: &Open, id: WindowId) -> (f64, f64) {
    let world = o.hosted.fixture.state().windows().world();
    let view = (world.windows.iter())
        .find(|v| v.id == id)
        .expect("its view");
    let r = view.rect;
    ((r.left() + r.right()) / 2.0, (r.top() + r.bottom()) / 2.0)
}

/// What T1.10 checks of a click on the card over window `c` while the mode is open (Alt held,
/// and Ctrl with `ctrl`: the cube's pointer entry): the press and its release go to no
/// client, the pointer moved during the closing enters none, and no other mode opens.
fn a_card_click_reaches_no_window(o: &mut Open, ctrl: bool) {
    let output = o.fixture().output_id();
    let [c, ..] = stack(o)[..] else {
        panic!("three windows");
    };
    let (x, y) = middle(o, c);
    o.fixture().pointer_at(x, y);
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    o.alt_and(KEY_TAB);
    pin.set(at(start, 600));
    o.frame(at(start, 600));
    if ctrl {
        o.fixture().key(KEY_LEFTCTRL, true);
    }
    let _ = seat(o);
    o.fixture().button(BTN_LEFT, true);
    assert!(
        matches!(o.phase(), Phase::Closing(_)),
        "the click closes it"
    );
    assert!(!owns_keyboard(o), "the keyboard back in the press");
    o.fixture().button(BTN_LEFT, false);
    o.fixture().pointer_by(3.0, 0.0);
    let events = seat(o);
    assert_eq!(
        pointer(&events),
        [],
        "no press, release or enter: {events:?}"
    );
    assert_eq!(
        o.shown(),
        Some((Mode::Declared(3), output)),
        "no other mode"
    );
    assert!(owns_pointer(o));
    if ctrl {
        o.fixture().key(KEY_LEFTCTRL, false);
    }
}

/// T1.10 (i) (m6, finding 1): a click on a card that closes the mode (Click(0) -> Close), Alt
/// and Ctrl held: the keyboard comes back in the press, the pointer does not. A pin: red by the
/// mutation "the pointer goes back with the keyboard".
#[test]
fn a_card_click_that_closes_gives_the_window_under_it_nothing() {
    let mut o = three(mode_3_clicking(OverviewAction::Close));
    a_card_click_reaches_no_window(&mut o, true);
}

/// T1.10 (ii) (m6, m1): a card click's choice that the fallback answers within the press (the
/// host's connection closed): the keyboard comes back in the press, the pointer does not.
#[test]
fn a_card_click_answered_at_once_gives_the_window_under_it_nothing() {
    let mut o = three(sample::modes());
    let (_ours, host) = FakePolicy::pair().expect("a socket pair");
    drop(std::mem::replace(&mut o.hosted.host, host));
    assert!(!o.hosted.readable());
    a_card_click_reaches_no_window(&mut o, false);
}

/// `modes` with mode 3 closing at once.
fn mode_3_at_once(
    mut modes: Vec<koke_policy::contract::DeclareOverview>,
) -> Vec<koke_policy::contract::DeclareOverview> {
    let three = (modes.iter_mut()).find(|m| m.id.0 == 3).expect("mode 3");
    three.body.as_mut().expect("a body").closing = OverviewClosing::AtOnce;
    modes
}

/// What T1.10 (iii) checks of a click on the card over window `c` of a mode that closes at once
/// within the press (Alt held): neither the press nor its release reaches a client, and the
/// pointer enters the window under it once the button is up.
fn an_at_once_card_click_reaches_no_window(o: &mut Open) {
    let [c, ..] = stack(o)[..] else {
        panic!("three windows");
    };
    let (x, y) = middle(o, c);
    o.fixture().pointer_at(x, y);
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    o.alt_and(KEY_TAB);
    pin.set(at(start, 600));
    o.frame(at(start, 600));
    let _ = seat(o);
    o.fixture().button(BTN_LEFT, true);
    assert_eq!(o.phase(), Phase::Inactive, "the click closes it at once");
    let pressed = seat(o);
    assert_eq!(pointer(&pressed), [], "no enter, no press: {pressed:?}");
    o.fixture().button(BTN_LEFT, false);
    let released = seat(o);
    assert!(
        !(released.iter()).any(|e| matches!(e, SeatEvent::Button { .. })),
        "no release: {released:?}"
    );
    assert_eq!(
        pointer_enters(&released).len(),
        1,
        "the pointer enters the window under it at the release: {released:?}"
    );
}

/// T1.10 (iii) (M8 R2 F1-4 (a)): a mode that closes at once, its card's click closing it: the
/// window under the card hears neither the press nor its release. A pin: red when the mode
/// hears the press before the seat does.
#[test]
fn an_at_once_card_click_that_closes_gives_the_window_under_it_nothing() {
    let mut o = three(mode_3_at_once(mode_3_clicking(OverviewAction::Close)));
    an_at_once_card_click_reaches_no_window(&mut o);
}

/// T1.10 (iv) (M8 R2 F1-4 (a)): a mode that closes at once, its card's click choosing the
/// card's window, which the fallback allows within the press (the host's connection closed):
/// the window under the card hears neither the press nor its release.
#[test]
fn an_at_once_card_click_answered_at_once_gives_the_window_under_it_nothing() {
    let mut o = three(mode_3_at_once(sample::modes()));
    let (_ours, host) = FakePolicy::pair().expect("a socket pair");
    drop(std::mem::replace(&mut o.hosted.host, host));
    assert!(!o.hosted.readable());
    an_at_once_card_click_reaches_no_window(&mut o);
}

/// T1.10 (v) (M8 R2 F1-4 (b)): a press during the closing of mode 3, held past its end and let
/// go where it was: the release reaches no client, and the pointer enters the window under it
/// once the button is up (not at the next motion).
#[test]
fn a_press_held_past_the_close_gives_the_pointer_back_at_its_release() {
    let mut o = three(sample::modes());
    let [c, ..] = stack(&o)[..] else {
        panic!("three windows");
    };
    let (x, y) = middle(&o, c);
    o.fixture().pointer_at(x, y);
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    alt_tab_open(&mut o, &pin, start);
    o.fixture().key_combo(&[KEY_ESC]);
    assert_eq!(o.phase(), Phase::Closing(Closing::Cancelled));
    o.fixture().button(BTN_LEFT, true);
    o.step(at(start, 9000));
    assert_eq!(o.phase(), Phase::Inactive);
    let held = seat(&mut o);
    assert_eq!(
        pointer(&held),
        [],
        "nothing while the button is down: {held:?}"
    );
    o.fixture().button(BTN_LEFT, false);
    let released = seat(&mut o);
    assert!(
        !(released.iter()).any(|e| matches!(e, SeatEvent::Button { .. })),
        "no release: {released:?}"
    );
    assert_eq!(
        pointer_enters(&released),
        [Some(toplevel(&o, c))],
        "{released:?}"
    );
}

/// T1.11 (M2): two keys typed before the answer both reach the window chosen, in order, and
/// the activation is not held off as typing.
#[test]
fn keys_typed_before_the_answer_reach_the_chosen_window_in_order() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    let (chosen, request) = activate(&mut o);
    o.fixture().key_combo(&[KEY_A]);
    o.fixture().key_combo(&[KEY_B]);
    assert_eq!(keys(&seat(&mut o)), []);
    o.hosted.answer(&request, Reply::Allow(true));
    let events = seat(&mut o);
    assert_eq!(enters(&events), [Some(toplevel(&o, chosen))]);
    let mut both = typed(KEY_A);
    both.extend(typed(KEY_B));
    assert_eq!(keys(&events), both);
    assert_eq!(o.hosted.activation_outcome(), Some(Outcome::Activated));
    assert_eq!(focus(&o), Some(chosen));
}

/// T1.12 (I1, finding 3; M8 R2 F1-9): Shift pressed during the mode (Alt+Tab, Shift+Tab), Alt
/// let go, the host allows; the window chosen gets the keyboard with no key held (the mode
/// took Shift's press: the enter lists the keys the clients were given alone), and Shift's
/// release, swallowed, is no key there but still clears Shift in it. Pins: red by the
/// mutations "a swallowed key tells no modifiers" and "an enter lists every key down"
/// (Smithay's `focus_enter_state` from `pressed_keys`).
#[test]
fn shift_held_across_the_release_is_let_go_in_the_client() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTSHIFT, true);
    o.fixture().key_combo(&[KEY_TAB]);
    o.fixture().key(KEY_LEFTALT, false);
    let (chosen, request) = activate(&mut o);
    o.hosted.answer(&request, Reply::Allow(true));
    let answered = seat(&mut o);
    assert_eq!(
        entered(&answered),
        [(Some(toplevel(&o, chosen)), Vec::new())],
        "Shift is no key held in the enter: {answered:?}"
    );
    o.step(at(start, 9000));
    assert_eq!(o.phase(), Phase::Inactive);
    let _ = seat(&mut o);
    o.fixture().key(KEY_LEFTSHIFT, false);
    let events = seat(&mut o);
    assert_eq!(keys(&events), [], "Shift's release is no key: {events:?}");
    let last = (events.iter().rev())
        .find_map(|e| match *e {
            SeatEvent::Modifiers { depressed } => Some(depressed),
            _ => None,
        })
        .expect("the modifiers told");
    assert_eq!(
        last & SHIFT_MASK,
        0,
        "Shift is up in the client: {events:?}"
    );
}

/// T1.12 (ii) (M8 R2 F1-9): a key the window focused before Alt+Tab was given and that is held
/// through the mode is among the keys of the chosen window's enter at the answer, and its
/// release reaches that window.
#[test]
fn a_key_held_from_before_the_mode_is_in_the_chosen_window_s_enter() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    o.fixture().key(KEY_B, true);
    let before = alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    let (chosen, request) = activate(&mut o);
    assert_ne!(chosen, before);
    o.hosted.answer(&request, Reply::Allow(true));
    let answered = seat(&mut o);
    assert_eq!(
        entered(&answered),
        [(Some(toplevel(&o, chosen)), vec![KEY_B])],
        "{answered:?}"
    );
    o.fixture().key(KEY_B, false);
    assert_eq!(keys(&seat(&mut o)), [(KEY_B, false)]);
}

/// T1.13a (m12): a refused choice gives the keyboard back at the refusal; the key typed
/// before it reaches the window focused before, and the closing goes back.
#[test]
fn a_refused_choice_gives_the_keys_back_at_the_refusal() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let before = alt_tab_open(&mut o, &pin, start);
    let at_open = stack(&o).iter().position(|&w| w == before);
    o.fixture().key(KEY_LEFTALT, false);
    let (_, request) = activate(&mut o);
    o.fixture().key_combo(&[KEY_A]);
    o.hosted.answer(&request, Reply::Allow(false));
    assert_eq!(o.phase(), Phase::Closing(Closing::Cancelled));
    assert!(!owns_keyboard(&o));
    assert_eq!(
        o.choice(),
        at_open,
        "the choice back to the one at the open"
    );
    let events = seat(&mut o);
    assert_eq!(enters(&events), [Some(toplevel(&o, before))]);
    assert_eq!(keys(&events), typed(KEY_A));
    assert_eq!(focus(&o), Some(before));
}

/// T1.13b (m12): a choice the host never answers gives the keyboard back at the deadline,
/// where the fallback answers in its stead; the key reaches the window it activated.
#[test]
fn a_choice_the_host_never_answers_lets_go_at_the_deadline() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    let (chosen, _request) = activate(&mut o);
    o.fixture().key_combo(&[KEY_A]);
    o.hosted.advance(50);
    assert!(owns_keyboard(&o), "before the deadline");
    o.hosted.advance(100);
    assert!(!owns_keyboard(&o), "at the deadline");
    let events = seat(&mut o);
    assert_eq!(focus(&o), Some(chosen), "the fallback allowed it");
    assert_eq!(enters(&events), [Some(toplevel(&o, chosen))]);
    assert_eq!(keys(&events), typed(KEY_A));
}

/// T1.14 (m3): the window chosen goes before the answer (which then never comes): the choice
/// is as refused, and the keyboard comes back; the key reaches the window focused before.
#[test]
fn a_chosen_window_that_goes_before_the_answer_gives_the_keys_back() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let before = alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    let (chosen, _request) = activate(&mut o);
    let gone = toplevel(&o, chosen);
    o.client.destroy_toplevel(gone).expect("destroyed");
    o.hosted
        .fixture
        .roundtrip(&mut o.client)
        .expect("a roundtrip");
    assert_eq!(o.phase(), Phase::Closing(Closing::Cancelled));
    assert!(!owns_keyboard(&o));
    let _ = seat(&mut o);
    o.fixture().key_combo(&[KEY_A]);
    let events = seat(&mut o);
    assert_eq!(keys(&events), typed(KEY_A), "{events:?}");
    assert_eq!(focus(&o), Some(before));
}

/// T1.14 (ii) (M8 R2 F1-3): the window chosen unmaps before the answer (its toplevel stays),
/// a key typed before: the pick is dropped as for a window that goes, the choice is as
/// refused and the keyboard comes back; the key reaches the window focused before once, and
/// neither the late allow nor the window's next mapping activates it.
#[test]
fn a_chosen_window_that_unmaps_before_the_answer_gives_the_keys_back() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let before = alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    let (chosen, request) = activate(&mut o);
    o.fixture().key_combo(&[KEY_A]);
    assert_eq!(keys(&seat(&mut o)), [], "the key waits for the answer");
    let unmapped = toplevel(&o, chosen);
    o.client.unmap(unmapped).expect("unmapped");
    o.hosted
        .fixture
        .roundtrip(&mut o.client)
        .expect("a roundtrip");
    assert_eq!(o.phase(), Phase::Closing(Closing::Cancelled));
    assert!(!owns_keyboard(&o), "the keyboard comes back");
    let outcomes = o.hosted.fixture.state().activation_outcomes().len();
    o.hosted.answer(&request, Reply::Allow(true));
    let events = seat(&mut o);
    assert_eq!(enters(&events), [Some(toplevel(&o, before))], "{events:?}");
    assert_eq!(keys(&events), typed(KEY_A), "{events:?}");
    assert_eq!(focus(&o), Some(before));
    o.client
        .ack_configure_and_attach(unmapped)
        .expect("mapped again");
    o.hosted
        .fixture
        .roundtrip(&mut o.client)
        .expect("a roundtrip");
    let since = &o.hosted.fixture.state().activation_outcomes()[outcomes..];
    assert!(
        since.iter().all(|&(w, _)| w != chosen),
        "no activation of the window unmapped: {since:?}"
    );
}

/// T1.19 (judgment-log 142.10; part 1's F8): an activation the policy answers with no verdict
/// (unreachable through the port, whose failover takes a wrong-kind answer as none) is told to
/// the overview as a refusal, as a switch of a group's is: the choice closes back and the
/// keyboard comes back, instead of the mode keeping it until its closing ends.
#[test]
fn an_activation_answered_with_no_verdict_is_as_refused() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let _before = alt_tab_open(&mut o, &pin, start);
    o.fixture().key(KEY_LEFTALT, false);
    let _ = activate(&mut o);
    assert!(owns_keyboard(&o), "it waits for the answer");
    let id = *(o.fixture().state().policy.activating.keys().next()).expect("an activation asked");
    let along = crate::app::policy::Along {
        commands: Vec::new(),
        version: 4,
        seq: None,
    };
    (o.fixture().state_mut()).answered(id, Reply::Commands(Vec::new()), along);
    assert_eq!(o.phase(), Phase::Closing(Closing::Cancelled));
    assert!(!owns_keyboard(&o), "the keyboard comes back");
}

/// T1.15 (M2): a quick tap whose closing ends before the answer: the key typed after it waits
/// for the answer all the same and reaches the window chosen, and the activation is not held
/// off as typing.
#[test]
fn a_quick_tap_whose_close_ends_before_the_answer_still_switches() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    o.alt_and(KEY_TAB);
    pin.set(at(start, 30));
    o.fixture().key(KEY_LEFTALT, false);
    let (chosen, request) = activate(&mut o);
    o.step(at(start, 9000));
    assert_eq!(o.phase(), Phase::Inactive, "the closing ended first");
    let _ = seat(&mut o);
    o.fixture().key_combo(&[KEY_A]);
    assert_eq!(keys(&seat(&mut o)), [], "the key waits for the answer");
    o.hosted.answer(&request, Reply::Allow(true));
    let events = seat(&mut o);
    assert_eq!(keys(&events), typed(KEY_A), "{events:?}");
    assert_eq!(o.hosted.activation_outcome(), Some(Outcome::Activated));
    assert_eq!(focus(&o), Some(chosen));
}

/// T1.16 (m7): a mode that closes at once (mode 4) holds the keys typed after its choice until
/// the answer as well, so they do not hold the activation off as typing.
#[test]
fn a_mode_closing_at_once_holds_the_keys_until_the_answer() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let _pin = Pin::at(start);
    o.alt_and(KEY_ESC);
    let _ = o.customs();
    o.fixture().key(KEY_LEFTALT, false);
    let (chosen, request) = activate(&mut o);
    assert_eq!(o.phase(), Phase::Inactive, "at once");
    let _ = seat(&mut o);
    o.fixture().key_combo(&[KEY_A]);
    assert_eq!(keys(&seat(&mut o)), [], "the key waits for the answer");
    o.hosted.answer(&request, Reply::Allow(true));
    assert_eq!(keys(&seat(&mut o)), typed(KEY_A));
    assert_eq!(o.hosted.activation_outcome(), Some(Outcome::Activated));
    assert_eq!(focus(&o), Some(chosen));
}

/// T1.16 (m7): today's switcher, standing in (no declared mode), holds the keys typed after its
/// choice until the answer too; they reach the window chosen.
#[test]
fn the_built_in_switcher_holds_the_keys_until_the_answer() {
    let mut o = Open::with(vec![mode(1)], false);
    let start = MonotonicClock.now();
    let _pin = Pin::at(start);
    o.alt_and(KEY_TAB);
    let output = o.fixture().output_id();
    assert_eq!(o.shown(), Some((Mode::Switcher, output)));
    o.fixture().key(KEY_LEFTALT, false);
    let (chosen, request) = activate(&mut o);
    let _ = seat(&mut o);
    o.fixture().key_combo(&[KEY_A]);
    assert_eq!(keys(&seat(&mut o)), [], "the key waits for the answer");
    o.hosted.answer(&request, Reply::Allow(true));
    let events = seat(&mut o);
    assert_eq!(keys(&events), typed(KEY_A), "{events:?}");
    assert_eq!(o.hosted.activation_outcome(), Some(Outcome::Activated));
    assert_eq!(focus(&o), Some(chosen));
}

/// M8 R2 F1-7: with no frame drawn, input during a closing leaves the input timer's deadline
/// where the closing's last step set it: a pointer moved every 10 ms does not push it on, and
/// the steps at the deadlines end the closing.
#[test]
fn input_during_a_closing_with_no_frame_leaves_its_deadline() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    alt_tab_open(&mut o, &pin, start);
    o.fixture().key_combo(&[KEY_ESC]);
    assert_eq!(o.phase(), Phase::Closing(Closing::Cancelled));
    let deadline = |o: &Open| o.hosted.fixture.state().overview_deadline();
    let first = deadline(&o).expect("a deadline while it closes");
    for k in 1..=4 {
        pin.set(at(start, 600 + 10 * k));
        o.fixture().pointer_by(1.0, 0.0);
        assert_eq!(deadline(&o), Some(first), "after {k} moves");
    }
    let mut steps = 0;
    while let Some(due) = deadline(&o) {
        steps += 1;
        assert!(steps < 1000, "the closing ends");
        pin.set(due);
        crate::app::input::repeat(o.fixture().state_mut(), due);
    }
    assert_eq!(o.phase(), Phase::Inactive);
}

/// W8-R2#9 (F1-7/I5): with no frame drawn, the opening's motion ends between the mode's last
/// step and the deadline that step set; an input then (one that does not step the mode)
/// leaves that deadline, and the step at it makes the mode active.
#[test]
fn an_opening_overview_keeps_its_input_deadline() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    o.alt_and(KEY_TAB);
    assert_eq!(o.phase(), Phase::Opening);
    // Off the 50 ms grid of the steps at the open, so that the motion ends between two steps.
    pin.set(at(start, 13));
    crate::app::input::repeat(o.fixture().state_mut(), at(start, 13));
    let input_deadline = |o: &Open| o.hosted.fixture.state().input_deadline();
    let mut steps = 0;
    while o.phase() == Phase::Opening {
        steps += 1;
        assert!(steps < 200, "the opening ends");
        let due = input_deadline(&o).expect("a deadline while it opens");
        let since = due.saturating_duration_since(start);
        let before = (start.checked_add(since - Duration::from_millis(1))).expect("a time");
        pin.set(before);
        o.fixture().pointer_by(1.0, 0.0);
        assert_eq!(
            input_deadline(&o),
            Some(due),
            "after an input {} ms in, still opening",
            since.as_millis() - 1
        );
        pin.set(due);
        crate::app::input::repeat(o.fixture().state_mut(), due);
    }
    assert_eq!(o.phase(), Phase::Active);
}
