// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the declared overview modes open, take input and close (O3; m7-plan 4.6, 4.9, 4.11;
//! m7-stage4-freeze 1.4): KO's sample (the wire fixture `overview-sample`) as a host of the
//! fourth stage declares it, over four groups on a row of the grid (group 1 shown; window
//! `a` in group 1, `b` in group 2), the host the test plays. Each closing kind, the held
//! modifiers, the keys (a corner's diagonal step too), hover and clicks on the frame drawn
//! last (each `Open::frame` is the render path's: the mode moves on, its frame is evaluated
//! and drawn, and DRAW keeps its hits), the drag with paging and both snap motions,
//! the wheel, the entry binding chain and the switcher's keys, the Custom round trip, the
//! downgrades, the CPU watch's stop, an output change by the scene's facts and a device
//! rebuild. Today's four Rust modes keep their own L2 tests.

use std::cell::Cell;
use std::f64::consts::{FRAC_PI_2, TAU};
use std::rc::Rc;
use std::time::Duration;

use koke_geom::{OutputFrame, OutputPhysical, Point, Scale120};
use koke_policy::contract::ui::{UiAnimation, UiSpring};
use koke_policy::contract::{
    ActivateGroupReply, ActivationSource, Command, DeclareOverview, Event, GridCell, GroupDecl,
    GroupId as PolicyGroupId, GroupSwitchCause, OverviewAction, OverviewCommand,
    OverviewCommandKind, OverviewCustom, OverviewModeId, OverviewSnap, OverviewTrigger,
    PolicyOutputId, Reply, Request, RequestKind, SnapEdge, ToPolicy,
};
use koke_time::{Clock as _, MonoTime};

use super::Hosted;
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::overview::modes::sample;
use crate::app::overview::{Mode, Phase};
use crate::app::policy::bridge::{policy_window, window};
use crate::app::policy::remote::RemoteLimits;
use crate::app::trial::{TrialPlace, Trials};
use crate::elements::scene::SceneSnapshot;
use crate::fx::CpuMeter;
use crate::input::{AxisFrame, AxisSource, InputEvent};
use crate::testkit::client::{ClientToplevel, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{
    BTN_LEFT, KEY_DELETE, KEY_DOWN, KEY_E, KEY_ENTER, KEY_ESC, KEY_LEFTALT, KEY_LEFTCTRL,
    KEY_LEFTMETA, KEY_RIGHT, KEY_TAB,
};
use crate::testkit::log_capture::capture;
use crate::wm::WindowId;

/// A time `ms` from now (the overview's clock is the monotonic one).
pub(super) fn later(ms: u64) -> MonoTime {
    MonotonicClock
        .now()
        .checked_add(Duration::from_millis(ms))
        .expect("a time")
}

/// The sample's mode `id`.
pub(super) fn mode(id: u32) -> DeclareOverview {
    sample::modes()
        .into_iter()
        .find(|m| m.id.0 == id)
        .expect("a sample mode")
}

/// The sample's batch with `modes` (each the sample's, changed as they are).
pub(super) fn batch(modes: Vec<DeclareOverview>) -> Vec<Command> {
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(
        modes
            .into_iter()
            .map(|m| Command::DeclareOverview(Box::new(m))),
    );
    batch
}

/// A host of the fourth stage over four groups and two windows (the module's setup), the
/// heavy effects' trials bypassed.
pub(super) struct Open {
    pub(super) hosted: Hosted,
    pub(super) client: TestClient,
    /// The windows and their toplevels: `a` first, then `b`.
    pub(super) windows: Vec<(WindowId, ClientToplevel)>,
}

impl Open {
    /// The sample's four modes declared, the groups on a row of the grid.
    pub(super) fn new() -> Self {
        Self::with(sample::modes(), false)
    }

    /// `modes` declared, the groups on a row of the grid, or on a 2×2 grid (`square`).
    pub(super) fn with(modes: Vec<DeclareOverview>, square: bool) -> Self {
        Self::speaking(modes, square, 4)
    }

    /// [`Self::with`] by a host of `version` (M8's sends: a host of the fifth stage).
    pub(super) fn speaking(modes: Vec<DeclareOverview>, square: bool, version: u32) -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().start_effects(Trials::open(TrialPlace {
            state: None,
            bypass: true,
            build: None,
        }));
        let mut hosted = Hosted::speaking(fixture, RemoteLimits::default(), version);
        let mut client = hosted.fixture.connect().expect("a client");
        let mut windows: Vec<(WindowId, ClientToplevel)> = Vec::new();
        for (x, y) in [(100.0, 100.0), (400.0, 300.0)] {
            let toplevel = hosted.map_placed(&mut client, x, y);
            let id = (hosted.fixture.state().windows().iter())
                .map(|(id, _)| id)
                .find(|id| windows.iter().all(|(w, _)| w != id))
                .expect("a new window");
            windows.push((id, toplevel));
        }
        let (a, b) = (windows[0].0, windows[1].0);
        let output = hosted.fixture.output_id();
        let groups = (1..=4)
            .map(|n| GroupDecl {
                id: PolicyGroupId(n),
                name: format!("{n}"),
                output: None,
                cell: Some(if square {
                    GridCell {
                        column: (n - 1) % 2,
                        row: (n - 1) / 2,
                    }
                } else {
                    GridCell {
                        column: n - 1,
                        row: 0,
                    }
                }),
            })
            .collect();
        hosted.send(vec![
            Command::DeclareGroups(groups),
            Command::SetGroup {
                id: policy_window(a),
                group: Some(PolicyGroupId(1)),
            },
            Command::SetGroup {
                id: policy_window(b),
                group: Some(PolicyGroupId(2)),
            },
            Command::ActivateGroup {
                output: PolicyOutputId(output.0),
                group: PolicyGroupId(1),
                transition: None,
            },
        ]);
        hosted.send(batch(modes));
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
        hosted.host.pending();
        Self {
            hosted,
            client,
            windows,
        }
    }

    pub(super) fn fixture(&mut self) -> &mut Fixture {
        &mut self.hosted.fixture
    }

    pub(super) fn shown(&self) -> Option<(Mode, crate::input::OutputId)> {
        self.hosted.fixture.state().overview_shown()
    }

    pub(super) fn phase(&self) -> Phase {
        self.hosted.fixture.state().overview_phase()
    }

    pub(super) fn choice(&self) -> Option<usize> {
        let output = self.hosted.fixture.output_id();
        (self.hosted.fixture.state().open_declared(output)).map(|open| open.choice())
    }

    /// Moves the mode on at `t` (the input timer).
    pub(super) fn step(&mut self, t: MonoTime) {
        self.fixture().state_mut().overview_due(t);
    }

    /// Draws the fixture's output's frame for `t` (the render path: the open mode moves on,
    /// its frame is evaluated and drawn, and its hits are the frame drawn).
    pub(super) fn frame(&mut self, t: MonoTime) -> SceneSnapshot {
        let output = self.fixture().output_id();
        self.fixture().state_mut().scene_at(output, t)
    }

    /// Super+E (config.toml's `expo`).
    pub(super) fn super_e(&mut self) {
        self.fixture().key(KEY_LEFTMETA, true);
        self.fixture().key_combo(&[KEY_E]);
        self.fixture().key(KEY_LEFTMETA, false);
    }

    /// Alt and `key` down, `key` up (Alt held).
    pub(super) fn alt_and(&mut self, key: u32) {
        self.fixture().key(KEY_LEFTALT, true);
        self.fixture().key_combo(&[key]);
    }

    /// Alt, Ctrl and the left button down at (400, 300).
    pub(super) fn pointer_entry(&mut self) {
        self.fixture().pointer_at(400.0, 300.0);
        self.fixture().key(KEY_LEFTALT, true);
        self.fixture().key(KEY_LEFTCTRL, true);
        self.fixture().button(BTN_LEFT, true);
    }

    /// The next request the host was sent.
    pub(super) fn request(&mut self) -> Request {
        self.hosted.request()
    }

    /// The Custom actions the host was told of since.
    pub(super) fn customs(&mut self) -> Vec<OverviewCustom> {
        (self.hosted.host.pending().into_iter())
            .filter_map(|msg| match msg {
                ToPolicy::Event(Event::OverviewCustom(custom)) => Some(custom),
                _ => None,
            })
            .collect()
    }

    /// The requests the host was sent since, but none.
    pub(super) fn requests(&mut self) -> Vec<RequestKind> {
        (self.hosted.host.pending().into_iter())
            .filter_map(|msg| match msg {
                ToPolicy::Request(request) => Some(request.kind),
                _ => None,
            })
            .collect()
    }

    /// The host answers a Custom action.
    pub(super) fn answer(&mut self, custom: &OverviewCustom, kind: OverviewCommandKind) {
        self.hosted.send(vec![Command::Overview(OverviewCommand {
            mode: custom.mode,
            kind,
            instance: custom.instance,
            request: custom.request,
        })]);
    }
}

fn group_reply(allow: bool) -> Reply {
    Reply::ActivateGroup(ActivateGroupReply {
        allow,
        transition: None,
    })
}

/// Mode 1 (a group grid, `AfterMotionAndAnswer`): config.toml's `expo` (Super+E) opens it
/// (the chain); Right steps, Return shows the group with the cause EXPO and the mode's id
/// (J-6696); it closes once its motion ended and the policy answered.
#[test]
fn a_mode_closing_after_motion_and_answer_waits_for_both() {
    let mut o = Open::new();
    o.super_e();
    let output = o.fixture().output_id();
    assert_eq!(o.shown(), Some((Mode::Declared(1), output)));
    assert_eq!(o.phase(), Phase::Opening);
    assert!(o.fixture().state().overview_owns_keyboard());
    o.step(later(3000));
    assert_eq!(o.phase(), Phase::Active);
    assert_eq!(o.choice(), Some(0), "the group shown");
    o.fixture().key_combo(&[KEY_RIGHT]);
    assert_eq!(o.choice(), Some(1));
    o.fixture().key_combo(&[KEY_ENTER]);
    let request = o.request();
    assert_eq!(
        request.kind,
        RequestKind::ActivateGroup {
            output: PolicyOutputId(output.0),
            group: PolicyGroupId(2),
            cause: GroupSwitchCause::Expo,
            mode: Some(OverviewModeId(1)),
        }
    );
    assert!(matches!(o.phase(), Phase::Closing(_)));
    o.step(later(6000));
    assert!(matches!(o.phase(), Phase::Closing(_)), "the answer awaited");
    o.hosted.answer(&request, group_reply(true));
    o.step(later(6000));
    assert_eq!(o.phase(), Phase::Inactive);
    assert!(!o.fixture().state().overview_owns_keyboard());
    assert_eq!(
        o.fixture().state().windows().shown_group(output),
        Some(crate::wm::groups::GroupId(2))
    );
}

/// A refusal turns the choice back to the one at the open, from where it is; the mode then
/// closes once its motion ended. A group the output shows already asks nothing.
#[test]
fn a_refusal_turns_the_choice_back_and_a_shown_group_asks_nothing() {
    let mut o = Open::new();
    o.super_e();
    o.step(later(3000));
    o.fixture().key_combo(&[KEY_RIGHT]);
    o.fixture().key_combo(&[KEY_ENTER]);
    let request = o.request();
    o.hosted.answer(&request, group_reply(false));
    assert_eq!(o.choice(), Some(0), "back to the group shown");
    o.step(later(6000));
    assert_eq!(o.phase(), Phase::Inactive);

    o.super_e();
    o.step(later(3000));
    o.fixture().key_combo(&[KEY_ENTER]);
    assert_eq!(o.requests(), [], "group 1 shows already");
    o.step(later(6000));
    assert_eq!(o.phase(), Phase::Inactive);
}

/// The declared Escape (`close`) and the opening binding again close without a choice; the
/// lock, the VT and a device rebuild end the mode at once and give the input back.
#[test]
fn escape_the_toggle_and_the_ends_at_once() {
    let mut o = Open::new();
    o.super_e();
    o.fixture().key_combo(&[KEY_RIGHT]);
    o.fixture().key_combo(&[KEY_ESC]);
    assert!(matches!(o.phase(), Phase::Closing(_)));
    assert_eq!(o.choice(), Some(0));
    o.step(later(6000));
    assert_eq!(o.phase(), Phase::Inactive);
    o.super_e();
    o.step(later(3000));
    o.super_e();
    assert!(
        matches!(o.phase(), Phase::Closing(_)),
        "the toggle closes it"
    );
    o.step(later(6000));
    for end in 0..2 {
        o.super_e();
        assert!(o.shown().is_some());
        match end {
            0 => o.fixture().state_mut().effects_device_lost(),
            _ => o
                .fixture()
                .state_mut()
                .end_overview(crate::app::overview::End::VtLeft),
        }
        assert_eq!(o.phase(), Phase::Inactive, "end {end}");
        assert!(!o.fixture().state().overview_owns_keyboard());
    }
}

/// U6 (J-6694): a corner's direction steps diagonally on a 2×2 grid.
#[test]
fn a_corner_direction_steps_diagonally() {
    let mut grid = mode(1);
    let body = grid.body.as_mut().expect("a body");
    body.inputs.push(koke_policy::contract::OverviewInput {
        on: OverviewTrigger::Key("Down".into()),
        action: Some(OverviewAction::Direction(SnapEdge::BottomRight)),
    });
    let mut o = Open::with(vec![grid], true);
    o.super_e();
    assert_eq!(o.choice(), Some(0));
    o.fixture().key_combo(&[KEY_DOWN]);
    assert_eq!(o.choice(), Some(3), "from (0, 0) to (1, 1)");
    o.fixture().key_combo(&[KEY_DOWN]);
    assert_eq!(o.choice(), Some(3), "past the grid it stays");
}

/// Mode 3 (`AfterMotion`, holding its modifiers): Alt+Tab opens it on the focused window and
/// its `Tab` steps at once; letting Alt go shows the chosen window (SWITCHER, the mode's id),
/// and it closes once its motion ended, whatever the answer.
#[test]
fn a_held_mode_chooses_when_its_modifiers_go_up() {
    let mut o = Open::new();
    let focus = o.fixture().state().windows().focus();
    o.alt_and(KEY_TAB);
    let output = o.fixture().output_id();
    assert_eq!(o.shown(), Some((Mode::Declared(3), output)));
    let chosen = o.choice().expect("open");
    o.fixture().key(KEY_LEFTALT, false);
    let request = o.request();
    let RequestKind::Activate {
        id, source, mode, ..
    } = request.kind
    else {
        panic!("an activation: {request:?}");
    };
    assert_eq!(source, Some(ActivationSource::Switcher));
    assert_eq!(mode, Some(OverviewModeId(3)));
    assert_ne!(Some(window(id)), focus, "the next window (item {chosen})");
    assert!(matches!(o.phase(), Phase::Closing(_)));
    o.step(later(6000));
    assert_eq!(o.phase(), Phase::Inactive, "not waiting for the answer");
}

/// m7-plan 4.6, 4.10 (F's losses): a device loss while the held switcher (mode 3) is open
/// ends it at once and gives the input back; letting Alt go after it chooses nothing (no
/// activation is asked), and Alt+Tab opens the switcher again.
#[test]
fn a_loss_while_the_held_switcher_is_open_gives_the_input_back_and_the_release_activates_nothing() {
    let mut o = Open::new();
    let focus = o.fixture().state().windows().focus();
    o.alt_and(KEY_TAB);
    let output = o.fixture().output_id();
    assert_eq!(o.shown(), Some((Mode::Declared(3), output)));
    let _ = o.requests();
    o.fixture().state_mut().effects_device_lost();
    assert_eq!(o.phase(), Phase::Inactive);
    assert!(!o.fixture().state().overview_owns_keyboard());
    o.fixture().key(KEY_LEFTALT, false);
    assert_eq!(o.requests(), [], "the release activates nothing");
    assert_eq!(o.fixture().state().windows().focus(), focus);
    assert_eq!(o.phase(), Phase::Inactive);

    o.alt_and(KEY_TAB);
    assert_eq!(o.shown(), Some((Mode::Declared(3), output)), "again");
    o.fixture().key(KEY_LEFTALT, false);
}

/// Mode 4 (`AtOnce`): Alt+Escape opens it and its Escape is a Custom action at once: the host
/// is told the mode, the action, the chosen window, the output, the host's revision, the
/// open's instance and request 1. Its `choose` shows that window and the mode is gone at
/// once; the same answer again, and one of an instance before, are dropped. (The host answers
/// the activation: the keys typed after a pick wait for its answer, judgment-log 142.)
#[test]
fn a_custom_answer_applies_once() {
    let mut o = Open::new();
    o.alt_and(KEY_ESC);
    let output = o.fixture().output_id();
    assert_eq!(o.shown(), Some((Mode::Declared(4), output)));
    let customs = o.customs();
    let [custom] = customs[..] else {
        panic!("one Custom action: {customs:?}");
    };
    assert_eq!(custom.mode, OverviewModeId(4));
    assert_eq!(custom.action, 2);
    assert_eq!(custom.output, PolicyOutputId(output.0));
    assert_eq!(custom.revision, mode(4).revision);
    assert_eq!(custom.request, 1);
    assert!(custom.instance > 0);
    assert!(custom.window.is_some());
    o.answer(&custom, OverviewCommandKind::Choose);
    let request = o.request();
    assert!(
        matches!(request.kind, RequestKind::Activate { mode: Some(OverviewModeId(4)), id, .. }
            if Some(id) == custom.window)
    );
    assert_eq!(o.phase(), Phase::Inactive, "at once");
    o.answer(&custom, OverviewCommandKind::Choose);
    assert_eq!(o.requests(), [], "applied once");
    o.hosted.answer(&request, Reply::Allow(true));
    o.fixture().key(KEY_LEFTALT, false);

    o.alt_and(KEY_ESC);
    let again = o.customs()[0];
    assert!(again.instance > custom.instance, "a new instance");
    assert_eq!(again.request, 1);
    o.answer(&custom, OverviewCommandKind::Close);
    assert_eq!(
        o.shown(),
        Some((Mode::Declared(4), output)),
        "the old open's answer"
    );
    o.answer(&again, OverviewCommandKind::Close);
    assert_eq!(o.phase(), Phase::Inactive);
}

/// A Custom action whose answer does not come by the deadline lapses: the mode stays open
/// and takes input again, and the late answer is dropped. Escape while one waits closes the
/// mode, and its answer is dropped too.
#[test]
fn a_custom_request_lapses_at_its_deadline_and_on_escape() {
    let mut o = Open::with(vec![grid_with_a_custom_down()], false);
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    o.super_e();
    o.fixture().key_combo(&[KEY_DOWN]);
    let custom = o.customs()[0];
    assert_eq!(custom.group, Some(PolicyGroupId(1)));
    o.fixture().key_combo(&[KEY_RIGHT]);
    assert_eq!(o.choice(), Some(0), "the scene stays while it waits");
    pin.set(at(start, 200));
    o.step(at(start, 200));
    o.fixture().key_combo(&[KEY_RIGHT]);
    assert_eq!(o.choice(), Some(1), "input again after the deadline");
    o.answer(&custom, OverviewCommandKind::Close);
    assert!(o.shown().is_some(), "the late answer dropped");

    o.fixture().key_combo(&[KEY_DOWN]);
    let second = o.customs()[0];
    assert!(second.request > custom.request);
    o.fixture().key_combo(&[KEY_ESC]);
    assert!(matches!(o.phase(), Phase::Closing(_)));
    o.answer(&second, OverviewCommandKind::Choose);
    assert_eq!(o.requests(), [], "it lapsed with the close");
}

/// The sample's grid (mode 1) with Down a Custom action.
fn grid_with_a_custom_down() -> DeclareOverview {
    let mut grid = mode(1);
    let body = grid.body.as_mut().expect("a body");
    body.inputs.push(koke_policy::contract::OverviewInput {
        on: OverviewTrigger::Key("Down".into()),
        action: Some(OverviewAction::Custom(9)),
    });
    grid
}

/// `ms` after `start`.
fn at(start: MonoTime, ms: u64) -> MonoTime {
    start
        .checked_add(Duration::from_millis(ms))
        .expect("a time")
}

/// CX11-1: the 100 ms deadline is kept by the clock, not by a frame's target time: a frame
/// drawn for a time past the deadline (the next vblank) does not lapse a request whose answer
/// then comes in time.
#[test]
fn a_frame_for_a_time_past_the_deadline_keeps_an_answer_that_comes_in_time() {
    let mut o = Open::new();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    o.alt_and(KEY_ESC);
    let custom = o.customs()[0];
    pin.set(at(start, 50));
    o.frame(at(start, 120));
    pin.set(at(start, 60));
    o.answer(&custom, OverviewCommandKind::Close);
    assert_eq!(o.phase(), Phase::Inactive, "the answer came in time");
}

/// CX11-1: past the deadline, before the timer or a frame lapses the request, the mode takes
/// input again and the late answer is dropped.
#[test]
fn past_the_deadline_with_no_timer_keys_act_and_the_answer_is_dropped() {
    let mut o = Open::with(vec![grid_with_a_custom_down()], false);
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    o.super_e();
    o.fixture().key_combo(&[KEY_DOWN]);
    let custom = o.customs()[0];
    pin.set(at(start, 150));
    o.fixture().key_combo(&[KEY_RIGHT]);
    assert_eq!(o.choice(), Some(1), "input again past the deadline");
    o.answer(&custom, OverviewCommandKind::Close);
    assert!(o.shown().is_some(), "the late answer dropped");
    assert!(matches!(o.phase(), Phase::Opening | Phase::Active));
}

/// CX11-2 (J-6790): while a Custom action waits, a drag that holds takes no input: a move
/// leaves DRAG_X, and the release neither snaps to another page, chooses nor runs
/// `on_release`. The answer then applies once.
#[test]
fn a_drag_that_holds_waits_with_a_custom_action() {
    let mut cube = mode(2);
    cube.body
        .as_mut()
        .expect("a body")
        .inputs
        .push(koke_policy::contract::OverviewInput {
            on: OverviewTrigger::Key("Alt+Ctrl+Down".into()),
            action: Some(OverviewAction::Custom(9)),
        });
    let mut o = Open::with(vec![cube], false);
    let start = MonotonicClock.now();
    let _pin = Pin::at(start);
    o.pointer_entry();
    let output = o.fixture().output_id();
    assert_eq!(o.shown(), Some((Mode::Declared(2), output)));
    o.fixture().key_combo(&[KEY_DOWN]);
    let customs = o.customs();
    let [custom] = customs[..] else {
        panic!("one Custom action: {customs:?}");
    };
    let choice = o.choice();
    o.fixture().pointer_by(-60.0, 0.0);
    let drag_x = |o: &mut Open, ms: u64| {
        let open = o.fixture().state().open_declared(output).expect("open");
        open.state_at(at(start, ms)).drag_x
    };
    assert_eq!(drag_x(&mut o, 0), 0.0, "the move waits");
    o.fixture().button(BTN_LEFT, false);
    assert_eq!(o.choice(), choice, "the release chooses nothing");
    assert_eq!(drag_x(&mut o, 1000), 0.0, "nor snaps to another page");
    assert_eq!(o.requests(), [], "nor runs on_release");
    assert!(o.customs().is_empty());
    o.answer(&custom, OverviewCommandKind::Close);
    assert!(matches!(o.phase(), Phase::Closing(_)), "the answer applies");
    o.answer(&custom, OverviewCommandKind::Close);
    assert_eq!(o.requests(), [], "once");
}

/// CP-M7-4 verify (CX11-2): the moves a held drag ignored while a Custom action waited are
/// not taken once the wait ends (its deadline passed): the drag goes on from where the pointer
/// is then, with no jump.
#[test]
fn a_held_drag_goes_on_without_a_jump_once_the_wait_ends() {
    let mut cube = mode(2);
    cube.body
        .as_mut()
        .expect("a body")
        .inputs
        .push(koke_policy::contract::OverviewInput {
            on: OverviewTrigger::Key("Alt+Ctrl+Down".into()),
            action: Some(OverviewAction::Custom(9)),
        });
    let mut o = Open::with(vec![cube], false);
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    o.pointer_entry();
    let output = o.fixture().output_id();
    o.fixture().key_combo(&[KEY_DOWN]);
    assert_eq!(o.customs().len(), 1);
    o.fixture().pointer_by(-60.0, 0.0);
    pin.set(at(start, 150));
    let drag_x = |o: &mut Open| {
        let open = o.fixture().state().open_declared(output).expect("open");
        open.state_at(at(start, 150)).drag_x
    };
    assert_eq!(drag_x(&mut o), 0.0, "the move while it waited");
    o.fixture().pointer_by(-10.0, 0.0);
    let ten = drag_x(&mut o);
    assert!(ten != 0.0, "the drag goes on once the wait ended");
    o.fixture().pointer_by(-60.0, 0.0);
    let seventy = drag_x(&mut o);
    let ratio = (seventy - ten) / ten;
    assert!((ratio - 6.0).abs() < 1e-6, "no jump: {ten} then {seventy}");
}

/// AU-11: a declared key kokeWM cannot read is warned of once for the mode's revision, not on
/// each open.
#[test]
fn a_declared_key_kokewm_cannot_read_is_warned_of_once() {
    const UNREADABLE: &str = "a declared mode's key kokeWM cannot read";
    let mut grid = mode(1);
    grid.body
        .as_mut()
        .expect("a body")
        .inputs
        .push(koke_policy::contract::OverviewInput {
            on: OverviewTrigger::Key("NoSuchKeyName".into()),
            action: Some(OverviewAction::Step(1)),
        });
    let mut o = Open::with(vec![grid], false);
    let ((), log) = capture(|| {
        for _ in 0..2 {
            o.super_e();
            assert!(o.shown().is_some(), "it opens");
            o.fixture().key_combo(&[KEY_ESC]);
            o.step(later(6000));
            assert_eq!(o.phase(), Phase::Inactive);
        }
    });
    assert_eq!(log.lines(UNREADABLE).len(), 1, "{log:?}");
}

/// `choose` resolves to the target fixed at the Custom: a window that went is nothing, and
/// the mode takes input again (another window is left: with none, it closes). A change of the
/// connection lapses the request.
#[test]
fn a_custom_choice_whose_window_went_is_nothing() {
    let mut o = Open::new();
    let b = o.windows[1].0;
    o.hosted.send(vec![Command::SetGroup {
        id: policy_window(b),
        group: Some(PolicyGroupId(1)),
    }]);
    o.alt_and(KEY_ESC);
    let custom = o.customs()[0];
    let gone = window(custom.window.expect("a window"));
    let toplevel = (o.windows.iter())
        .find(|(id, _)| *id == gone)
        .map(|(_, t)| *t)
        .expect("its toplevel");
    o.client.unmap(toplevel).expect("unmapped");
    o.hosted
        .fixture
        .roundtrip(&mut o.client)
        .expect("a roundtrip");
    o.answer(&custom, OverviewCommandKind::Choose);
    assert_eq!(o.requests(), []);
    assert!(o.shown().is_some(), "still open");
    let output = o.fixture().output_id();
    assert!(
        !(o.fixture().state().open_declared(output))
            .expect("open")
            .asking()
    );

    o.fixture().key_combo(&[KEY_ESC]);
    let next = o.customs()[0];
    o.fixture().state_mut().overview_connection_changed();
    assert!(
        !(o.fixture().state().open_declared(output))
            .expect("open")
            .asking()
    );
    o.answer(&next, OverviewCommandKind::Close);
    assert!(o.shown().is_some(), "dropped: it lapsed");
}

/// CX3-5: a hand-over to FloatingPolicy ends an open declared mode at once and gives the
/// input back; an answer from the old connection does nothing. GiveUp does the same.
#[test]
fn a_downgrade_ends_the_mode_and_gives_the_input_back() {
    let mut o = Open::new();
    o.alt_and(KEY_ESC);
    let custom = o.customs()[0];
    o.fixture().state_mut().toggle_policy_fallback();
    assert_eq!(o.phase(), Phase::Inactive);
    assert!(!o.fixture().state().overview_owns_keyboard());
    o.fixture().state_mut().toggle_policy_fallback();
    o.answer(&custom, OverviewCommandKind::Choose);
    assert_eq!(o.requests(), []);
    o.fixture().key(KEY_LEFTALT, false);

    o.super_e();
    assert!(o.shown().is_some());
    o.fixture().state_mut().policy_given_up();
    assert_eq!(o.phase(), Phase::Inactive);
    assert!(!o.fixture().state().overview_owns_keyboard());
}

/// A saving hot reload (the same modes declared again, mode 1's background changed) keeps the
/// open mode on the declaration it opened with; a batch that forgets its id closes it.
#[test]
fn a_hot_reload_keeps_the_open_mode_and_a_forget_closes_it() {
    let mut o = Open::new();
    o.super_e();
    let output = o.fixture().output_id();
    let instance = o.fixture().state().declared_open_instance();
    let mut changed = mode(1);
    changed.body.as_mut().expect("a body").background = 0x1020_30ff;
    o.hosted
        .send(batch(vec![changed, mode(2), mode(3), mode(4)]));
    assert_eq!(o.shown(), Some((Mode::Declared(1), output)));
    assert_eq!(o.fixture().state().declared_open_instance(), instance);
    let open = o.fixture().state().open_declared(output).expect("open");
    assert_eq!(
        open.mode.background.value, 255,
        "the declaration it opened with"
    );
    o.hosted.send(batch(vec![mode(2)]));
    assert!(
        matches!(o.phase(), Phase::Closing(_)),
        "forgotten: it closes"
    );
}

/// Mode 2 (the cube's entry, a group row from the group shown, paging): Alt+Ctrl+BTN_LEFT
/// opens it (before today's cube); 60 px left at speed_spin_horiz 0.02 is −1.2 rad, page −1
/// of four (reversed: item 1, group 2); the 350 ms timed snap moves to −π/2; the release
/// shows group 2 with the cause CUBE and the mode's id.
#[test]
fn the_drag_pages_and_snaps_by_the_timed_motion() {
    let mut o = Open::new();
    o.pointer_entry();
    let output = o.fixture().output_id();
    assert_eq!(o.shown(), Some((Mode::Declared(2), output)));
    o.fixture().pointer_by(-60.0, 0.0);
    let x = {
        let open = o.fixture().state().open_declared(output).expect("open");
        open.state_at(later(0)).drag_x
    };
    assert!((x + 1.2).abs() < 1e-9, "{x}");
    o.fixture().button(BTN_LEFT, false);
    assert_eq!(o.choice(), Some(1));
    let request = o.request();
    assert_eq!(
        request.kind,
        RequestKind::ActivateGroup {
            output: PolicyOutputId(output.0),
            group: PolicyGroupId(2),
            cause: GroupSwitchCause::Cube,
            mode: Some(OverviewModeId(2)),
        }
    );
    let open = o.fixture().state().open_declared(output).expect("open");
    let mid = open.state_at(later(100)).drag_x;
    let end = open.state_at(later(1000)).drag_x;
    assert!(mid > -FRAC_PI_2 && mid < -1.2 + 1e-9, "{mid}");
    assert!((end + FRAC_PI_2).abs() < 1e-9, "{end}");
    let _ = TAU;
}

/// 12 の 10: a spring snap (the declared option) lands at the page too, from the release's
/// velocity; COUNT is the items at the open.
#[test]
fn a_spring_snap_lands_at_the_page() {
    let mut cube = mode(2);
    let drag = cube
        .body
        .as_mut()
        .expect("a body")
        .drag
        .as_mut()
        .expect("a drag");
    drag.snap_animation = Some(UiAnimation::Spring(UiSpring {
        response: 0.3,
        damping_fraction: 1.0,
    }));
    drag.snap_animation_from_config = None;
    drag.snap_to = Some(OverviewSnap::Pages(koke_policy::contract::OverviewPaging {
        period: TAU,
        reversed: false,
    }));
    let mut o = Open::with(vec![cube], false);
    o.pointer_entry();
    let output = o.fixture().output_id();
    o.fixture().pointer_by(-60.0, 0.0);
    o.fixture().button(BTN_LEFT, false);
    assert_eq!(o.choice(), Some(3), "page −1, not reversed: item 3");
    let open = o.fixture().state().open_declared(output).expect("open");
    let end = open.state_at(later(5000)).drag_x;
    assert!((end + FRAC_PI_2).abs() < 1e-6, "{end}");
}

/// 12 の 11: one notch is one step (v120 / 120), a frame without v120 counts 15 logical px a
/// notch (a part of a notch, a part of a step), clamped at the wheel's most.
#[test]
fn the_wheel_steps_by_notches() {
    let mut o = Open::new();
    o.pointer_entry();
    let output = o.fixture().output_id();
    let step = o.fixture().state().config().effects.cube.speed_zoom;
    let wheel = |o: &mut Open, v120: i32, value: f64| {
        o.fixture().inject(InputEvent::PointerAxis(AxisFrame {
            source: AxisSource::Wheel,
            relative_direction: [smithay::backend::input::AxisRelativeDirection::Identical; 2],
            value: [0.0, value],
            v120: [0, v120],
            stop: [false, false],
            time_us: 0,
        }));
        (o.fixture().state().open_declared(output).expect("open"))
            .state_at(later(0))
            .wheel
    };
    assert!((wheel(&mut o, 120, 15.0) - step).abs() < 1e-9);
    assert!(
        (wheel(&mut o, 0, 7.5) - 1.5 * step).abs() < 1e-9,
        "half a notch"
    );
    assert!(
        (wheel(&mut o, 120 * 100, 0.0) - 1.0).abs() < 1e-9,
        "the most"
    );
}

/// Hover chooses the item under the pointer (mode 1's `pointer_chooses`) on the frame
/// drawn last; a click on a tile with no window under it shows its group (EXPO).
#[test]
fn hover_and_a_click_go_by_the_last_frame() {
    let mut o = Open::new();
    o.super_e();
    o.step(later(3000));
    o.frame(later(3000));
    let output = o.fixture().output_id();
    let centre = |o: &Open, item: usize| -> Point<f64, OutputPhysical> {
        let open = o
            .hosted
            .fixture
            .state()
            .open_declared(output)
            .expect("open");
        let node = (open.frame.as_ref().expect("a frame").draws().iter())
            .find(|n| n.item.is_some_and(|(i, _)| i == item))
            .expect("the item's node");
        let c = node.quad.corners();
        Point::new((c[0].x() + c[2].x()) / 2.0, (c[0].y() + c[2].y()) / 2.0)
    };
    let p = centre(&o, 2);
    o.fixture().pointer_at(p.x(), p.y());
    assert_eq!(o.choice(), Some(2), "hovered");
    o.fixture().button(BTN_LEFT, true);
    o.fixture().button(BTN_LEFT, false);
    let request = o.request();
    assert!(matches!(
        request.kind,
        RequestKind::ActivateGroup {
            group: PolicyGroupId(3),
            mode: Some(OverviewModeId(1)),
            ..
        }
    ));
}

/// Every reading `step` past the one before.
#[derive(Debug)]
pub(super) struct Ticking {
    now: Cell<Duration>,
    step: Duration,
}

impl Ticking {
    /// From zero, `step` a reading.
    pub(super) fn by(step: Duration) -> Self {
        Self {
            now: Cell::new(Duration::ZERO),
            step,
        }
    }
}

impl CpuMeter for Ticking {
    fn taken(&self) -> Duration {
        let now = self.now.get() + self.step;
        self.now.set(now);
        now
    }
}

/// J-6649, J-6691: a frame over 868 µs stops the mode at once: it ends for the budget, does
/// not open again (`kokectl` tells it stopped), and Alt+Tab goes to the policy's order when
/// the stopped mode is the switcher's; `kokectl effects reset` brings it back.
#[test]
fn the_cpu_watch_s_stop_ends_the_mode_for_the_session() {
    let mut o = Open::new();
    o.fixture()
        .state_mut()
        .declared_overviews
        .set_meter(Rc::new(Ticking {
            now: Cell::new(Duration::ZERO),
            step: Duration::from_millis(2),
        }));
    o.alt_and(KEY_TAB);
    assert!(o.shown().is_some());
    o.frame(later(16));
    assert_eq!(o.phase(), Phase::Inactive);
    o.fixture().key(KEY_LEFTALT, false);
    let stopped: Vec<(u32, Option<String>)> = (o.fixture().state().overview_modes_status())
        .into_iter()
        .map(|m| (m.id, m.stopped))
        .collect();
    assert!(stopped.contains(&(3, Some("cpu".into()))), "{stopped:?}");
    o.alt_and(KEY_TAB);
    assert_eq!(o.shown(), None, "Alt+Tab is the policy's now");
    o.fixture().key(KEY_LEFTALT, false);
    o.fixture().state_mut().reset_overview_watch();
    o.fixture()
        .state_mut()
        .declared_overviews
        .set_meter(Rc::new(Ticking {
            now: Cell::new(Duration::ZERO),
            step: Duration::ZERO,
        }));
    o.alt_and(KEY_TAB);
    assert!(o.shown().is_some(), "back after the reset");
}

/// CX2-9: an output change ends a mode whose scene places miniatures (mode 1); one of the
/// windows in place alone (mode 4) goes on.
#[test]
fn an_output_change_ends_the_mode_by_its_scene_s_facts() {
    let mut o = Open::new();
    let output = o.fixture().output_id();
    let rescaled = |o: &Open| {
        let f = o
            .hosted
            .fixture
            .state()
            .output_frame(output)
            .expect("a frame");
        let scale =
            Scale120::from_wire(if f.scale().as_f64() > 1.5 { 120 } else { 240 }).expect("a scale");
        OutputFrame::new(f.origin(), f.mode_size(), scale, f.transform()).expect("scaled")
    };
    o.super_e();
    let changed = rescaled(&o);
    o.fixture().change_output(changed);
    assert_eq!(o.phase(), Phase::Inactive);
    o.alt_and(KEY_ESC);
    assert!(o.shown().is_some());
    let back = rescaled(&o);
    o.fixture().change_output(back);
    assert_eq!(
        o.shown(),
        Some((Mode::Declared(4), output)),
        "in place: it goes on"
    );
}

/// The chain: with no declared mode naming `expo`, Super+E opens today's expo.
#[test]
fn with_no_declared_mode_the_chain_opens_today_s_mode() {
    let mut o = Open::with(vec![mode(2)], false);
    o.super_e();
    let output = o.fixture().output_id();
    assert_eq!(o.shown(), Some((Mode::Expo, output)));
}

/// The window item `index` of the open mode's last frame.
fn item_window(o: &mut Open, index: usize) -> WindowId {
    o.frame(later(0));
    let output = o.fixture().output_id();
    let open = o.fixture().state().open_declared(output).expect("open");
    match open.frame.as_ref().expect("a frame").items[index].id {
        crate::app::overview::modes::ItemId::Window(w) => window(w),
        other => panic!("a window item: {other:?}"),
    }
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

/// A window that goes while a window mode is open: the choice stays on its window (as
/// today's switcher's round keeps it), so letting Alt go shows the window chosen; when the
/// chosen window itself goes, letting Alt go does not leave the mode open with the input.
#[test]
fn the_choice_follows_its_window_when_the_items_change() {
    let mut o = Open::new();
    o.alt_and(KEY_TAB);
    if o.choice() != Some(1) {
        o.fixture().key_combo(&[KEY_TAB]);
    }
    assert_eq!(o.choice(), Some(1));
    let chosen = item_window(&mut o, 1);
    let before = item_window(&mut o, 0);
    unmap(&mut o, before);
    o.fixture().key(KEY_LEFTALT, false);
    let requests = o.requests();
    assert!(
        matches!(requests[..], [RequestKind::Activate { id, .. }] if window(id) == chosen),
        "the window chosen: {requests:?}"
    );
    o.step(later(6000));
    assert_eq!(o.phase(), Phase::Inactive);

    let mut o = Open::new();
    o.alt_and(KEY_TAB);
    if o.choice() != Some(1) {
        o.fixture().key_combo(&[KEY_TAB]);
    }
    let chosen = item_window(&mut o, 1);
    unmap(&mut o, chosen);
    o.fixture().key(KEY_LEFTALT, false);
    o.step(later(6000));
    assert_eq!(o.phase(), Phase::Inactive, "not left open");
    assert!(!o.fixture().state().overview_owns_keyboard());
}

/// Letting the held modifiers go while a Custom action waits is not lost: the release's
/// action runs (the request lapses, its late answer dropped), so the holding mode does not
/// stay open once Alt is up.
#[test]
fn letting_the_held_modifiers_go_while_a_custom_waits_still_chooses() {
    let mut o = Open::new();
    o.alt_and(KEY_TAB);
    o.fixture().key_combo(&[KEY_DELETE]);
    let customs = o.customs();
    let [custom] = customs[..] else {
        panic!("one Custom action: {customs:?}");
    };
    o.fixture().key(KEY_LEFTALT, false);
    let requests = o.requests();
    assert!(
        matches!(requests[..], [RequestKind::Activate { .. }]),
        "the release shows the window chosen: {requests:?}"
    );
    o.answer(&custom, OverviewCommandKind::Close);
    o.step(later(6000));
    assert_eq!(o.phase(), Phase::Inactive);
    assert!(!o.fixture().state().overview_owns_keyboard());
}

/// A mode that ends at once while its choice is asked (here the VT) forgets the question:
/// the next mode that closes after the motion and the answer does not wait for the old
/// answer.
#[test]
fn an_end_at_once_forgets_the_choice_asked() {
    let mut o = Open::new();
    o.super_e();
    o.step(later(3000));
    o.fixture().key_combo(&[KEY_RIGHT]);
    o.fixture().key_combo(&[KEY_ENTER]);
    let _unanswered = o.request();
    o.fixture()
        .state_mut()
        .end_overview(crate::app::overview::End::VtLeft);
    assert_eq!(o.phase(), Phase::Inactive);
    o.super_e();
    o.step(later(3000));
    o.fixture().key_combo(&[KEY_ESC]);
    o.step(later(6000));
    assert_eq!(o.phase(), Phase::Inactive, "no old answer awaited");
    assert!(!o.fixture().state().overview_owns_keyboard());
}

/// The budget sends the switcher's path back (the declared switcher, mode 3, draws with it):
/// Alt+Tab is the policy's order, and the declared switcher does not take it.
#[test]
fn a_budget_that_sends_the_switcher_s_path_back_gives_alt_tab_to_the_policy() {
    use koke_render::{FrameTimes, PassTimes};

    use crate::app::effects::{Effect, PassEffects, PassKind};

    let mut o = Open::new();
    let over = FrameTimes::Measured(PassTimes {
        mip_gen: Some(Duration::from_millis(5)),
        ..PassTimes::default()
    });
    let by = PassEffects::default().with(PassKind::MipGen, Effect::Switcher);
    let output = o.fixture().output_id();
    for i in 0..24 {
        let at = later(16 * i);
        o.fixture()
            .state_mut()
            .effects_mut()
            .settled(output, at, over, &by);
    }
    o.fixture().state_mut().follow_switcher_keys();
    o.alt_and(KEY_TAB);
    assert_eq!(o.shown(), None, "Alt+Tab is the policy's");
}
