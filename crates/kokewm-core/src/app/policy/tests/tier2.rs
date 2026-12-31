// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the app with a policy host of the second stage of the contract (ADR-022 decisions 6,
//! 7, 10, 15, 17, 20; m4-stage2-freeze 7): the commands along an answer, the batches that
//! declare, the groups, the declarations' life through a handover and GiveUp, and a host of
//! the first stage alone, which kokeWM refuses (k = 2).

use koke_policy::contract::{
    ActivateGroupReply, BindingAction, BindingDecl, BindingFlags, CallbackId, Command,
    DeclarationKind, Event, FractionRect, GridCell, GroupDecl, GroupId, GroupSwitchCause,
    PolicyOutputId, Reply, RequestKind, SnapEdge, SnapResult, SnapTrigger, SnapZone, SnapZoneId,
    ToPolicy,
};
use koke_policy::declarations::builtin_snap_zones;

use super::{FakePolicy, Hosted, bridge};
use crate::app::activation::Outcome;
use crate::testkit::client::TestClient;
use crate::testkit::input_codes::{
    KEY_2, KEY_A, KEY_B, KEY_C, KEY_E, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT,
    KEY_P, KEY_TAB,
};
use crate::wm::WindowId;

/// The tag kokeWM keeps for window `id`.
fn tag_of(hosted: &Hosted, id: WindowId) -> String {
    let world = hosted.fixture.state().windows().world();
    world
        .windows
        .iter()
        .find(|w| w.id == id)
        .map(|w| w.tag.clone())
        .unwrap_or_default()
}

fn tag(id: WindowId, tag: &str) -> Command {
    Command::SetTag {
        id: bridge::policy_window(id),
        tag: tag.into(),
    }
}

/// ADR-022 decision 20: an answer that comes after its deadline is dropped with the commands
/// along it, and the host is told (FloatingPolicy decided in its stead).
#[test]
fn commands_along_a_late_answer_are_dropped() {
    let mut hosted = Hosted::tier2();
    let mut asked = hosted.activation_asked();
    hosted.advance(100);
    hosted.settle(&mut asked);
    assert_eq!(hosted.fixture.state().window_focus(), Some(asked.idb));

    hosted.advance(1);
    hosted.answer_along(
        &asked.request,
        Reply::Allow(true),
        vec![tag(asked.ida, "late")],
    );
    hosted.settle(&mut asked);

    assert_eq!(tag_of(&hosted, asked.ida), "", "not applied");
    assert_eq!(hosted.dropped(), [asked.request.seq]);
}

/// B9-02 with decision 20: an answer of another kind is as none; the commands along it are
/// dropped with it, and FloatingPolicy's answer applies.
#[test]
fn commands_along_an_answer_of_another_kind_are_dropped() {
    let mut hosted = Hosted::tier2();
    let mut asked = hosted.activation_asked();

    hosted.answer_along(
        &asked.request,
        Reply::Commands(Vec::new()),
        vec![tag(asked.ida, "other")],
    );
    hosted.settle(&mut asked);

    assert_eq!(hosted.fixture.state().window_focus(), Some(asked.idb));
    assert_eq!(tag_of(&hosted, asked.ida), "");
    assert_eq!(hosted.dropped(), [asked.request.seq]);
}

/// B6-03 with decision 20: kokeWM's typing rule holds the activation off; the commands
/// along its answer go with it.
#[test]
fn commands_along_an_activation_typing_holds_off_are_dropped() {
    let mut hosted = Hosted::tier2();
    let mut asked = hosted.activation_asked();
    hosted.fixture.key(KEY_A, true);
    hosted.fixture.key(KEY_A, false);
    hosted.settle(&mut asked);

    hosted.answer_along(
        &asked.request,
        Reply::Allow(true),
        vec![tag(asked.ida, "typed")],
    );
    hosted.settle(&mut asked);

    assert_eq!(hosted.activation_outcome(), Some(Outcome::Typing));
    assert_eq!(tag_of(&hosted, asked.ida), "");
    assert_eq!(hosted.dropped(), [asked.request.seq]);
}

/// m4-stage2-freeze 7.7: an activation allowed while the session is locked waits for the
/// unlock with the commands along its answer, which apply with it then.
#[test]
fn commands_along_a_locked_activation_wait_for_the_unlock() {
    let mut hosted = Hosted::tier2();
    let mut asked = hosted.activation_asked();
    hosted.fixture.state_mut().activation_lock_changed(true);

    hosted.answer_along(
        &asked.request,
        Reply::Allow(true),
        vec![tag(asked.ida, "along")],
    );
    hosted.settle(&mut asked);
    assert_eq!(tag_of(&hosted, asked.ida), "", "it waits");

    hosted.fixture.state_mut().activation_lock_changed(false);
    hosted.settle(&mut asked);
    assert_eq!(tag_of(&hosted, asked.ida), "along");
    assert_eq!(hosted.fixture.state().window_focus(), Some(asked.idb));
    assert_eq!(hosted.dropped(), Vec::<u64>::new());
}

/// m4-stage2-freeze 7.7: the window of an activation that waits for its map goes: the
/// commands along its answer go too, and the host is told.
#[test]
fn commands_along_a_waiting_activation_are_dropped_with_its_window() {
    let mut hosted = Hosted::tier2();
    let mut asked = hosted.activation_asked();
    asked.b.unmap(asked.wb).expect("unmapped");
    hosted.settle(&mut asked);
    hosted.answer_along(
        &asked.request,
        Reply::Allow(true),
        vec![tag(asked.ida, "gone")],
    );
    hosted.settle(&mut asked);
    assert_eq!(hosted.activation_outcome(), Some(Outcome::UntilMapped));
    assert_eq!(hosted.dropped(), Vec::<u64>::new(), "it waits");

    asked.b.destroy_toplevel(asked.wb).expect("destroyed");
    hosted.settle(&mut asked);

    assert_eq!(tag_of(&hosted, asked.ida), "");
    assert_eq!(hosted.dropped(), [asked.request.seq]);
}

/// m4-stage2-freeze 7.7: the commands along a waiting activation apply after the commands the
/// host sent meanwhile (checked against the world as it is then).
#[test]
fn commands_along_a_waiting_activation_apply_after_commands_sent_meanwhile() {
    let mut hosted = Hosted::tier2();
    let mut asked = hosted.activation_asked();
    hosted.fixture.state_mut().activation_lock_changed(true);
    hosted.answer_along(
        &asked.request,
        Reply::Allow(true),
        vec![tag(asked.ida, "along")],
    );
    hosted.send(vec![tag(asked.ida, "meanwhile")]);
    assert_eq!(tag_of(&hosted, asked.ida), "meanwhile");

    hosted.fixture.state_mut().activation_lock_changed(false);
    hosted.settle(&mut asked);

    assert_eq!(tag_of(&hosted, asked.ida), "along");
}

/// Two groups on any output at cells (0, 0) and (1, 0).
fn two_groups() -> Vec<GroupDecl> {
    numbered_groups(2)
}

fn numbered_groups(count: u32) -> Vec<GroupDecl> {
    (1..=count)
        .map(|n| GroupDecl {
            id: GroupId(n),
            name: format!("{n}"),
            output: None,
            cell: Some(GridCell {
                column: n - 1,
                row: 0,
            }),
        })
        .collect()
}

/// Two windows of `client`, the first at the origin in group 1 and the second at (300, 300)
/// in group 2, the output showing group 1, all declared in one batch of the host's.
fn grouped(hosted: &mut Hosted, client: &mut TestClient) -> (WindowId, WindowId) {
    hosted.map_placed(client, 0.0, 0.0);
    hosted.map_placed(client, 300.0, 300.0);
    let corners = hosted.corners();
    let (first, second) = (corners[0].0, corners[1].0);
    let output = PolicyOutputId(hosted.fixture.output_id().0);
    hosted.send(vec![
        Command::ResetDeclarations,
        Command::DeclareGroups(two_groups()),
        Command::SetGroup {
            id: bridge::policy_window(first),
            group: Some(GroupId(1)),
        },
        Command::SetGroup {
            id: bridge::policy_window(second),
            group: Some(GroupId(2)),
        },
        Command::ActivateGroup {
            output,
            group: GroupId(1),
            transition: None,
        },
    ]);
    (first, second)
}

/// Which of `ids` are shown.
fn shown(hosted: &Hosted, ids: &[WindowId]) -> Vec<bool> {
    let windows = hosted.fixture.state().windows();
    ids.iter().map(|&id| windows.is_shown(id)).collect()
}

/// ADR-022 decisions 10, 17: one batch declares groups, puts windows in them and switches the
/// output to one (each command checked against the groups the batch declared before it); the
/// windows of the other group are hidden, and the world shows the groups.
#[test]
fn a_batch_declares_groups_and_switches_to_one() {
    let mut hosted = Hosted::tier2();
    let mut client = hosted.fixture.connect().expect("a client");
    let (first, second) = grouped(&mut hosted, &mut client);

    assert_eq!(shown(&hosted, &[first, second]), [true, false]);
    let world = hosted.fixture.state_mut().policy_world_now();
    assert_eq!(world.groups, two_groups());
    assert_eq!(world.outputs[0].active_group, Some(GroupId(1)));
    let groups: Vec<_> = world.windows.iter().map(|w| w.group).collect();
    assert_eq!(groups, [Some(GroupId(1)), Some(GroupId(2))]);
    assert_eq!(
        hosted.fixture.state().window_focus(),
        Some(first),
        "the hidden window lost the focus"
    );
}

/// m4-stage2-freeze 7.5: a group declared away and back in one batch moves no window.
#[test]
fn a_group_declared_away_and_back_in_one_batch_moves_nothing() {
    let mut hosted = Hosted::tier2();
    let mut client = hosted.fixture.connect().expect("a client");
    let (first, second) = grouped(&mut hosted, &mut client);

    hosted.send(vec![
        Command::ResetDeclarations,
        Command::DeclareGroups(Vec::new()),
        Command::DeclareGroups(two_groups()),
    ]);

    assert_eq!(shown(&hosted, &[first, second]), [true, false]);
    let world = hosted.fixture.state_mut().policy_world_now();
    let groups: Vec<_> = world.windows.iter().map(|w| w.group).collect();
    assert_eq!(groups, [Some(GroupId(1)), Some(GroupId(2))]);
}

/// m4-stage2-freeze 7.5 (CP-M4-1 H3-2): one batch places a window on the other output (at a
/// new size, so the place waits for the client's commit) and declares its group away; the
/// window goes into the group of the output it is placed on, and is shown there.
#[test]
fn a_window_placed_on_another_output_as_its_group_goes_is_shown_there() {
    let mut hosted = Hosted::speaking(
        crate::testkit::fixture::Fixture::two_outputs().expect("a fixture"),
        super::RemoteLimits::default(),
        2,
    );
    let mut client = hosted.fixture.connect().expect("a client");
    let toplevel = hosted.map_placed(&mut client, 0.0, 0.0);
    let window = hosted.corners()[0].0;
    let outputs: Vec<PolicyOutputId> = hosted
        .fixture
        .output_ids()
        .into_iter()
        .map(|o| PolicyOutputId(o.0))
        .collect();
    let groups = numbered_groups(3);
    let show = |output: PolicyOutputId, group: u32| Command::ActivateGroup {
        output,
        group: GroupId(group),
        transition: None,
    };
    hosted.send(vec![
        Command::ResetDeclarations,
        Command::DeclareGroups(groups.clone()),
        Command::SetGroup {
            id: bridge::policy_window(window),
            group: Some(GroupId(1)),
        },
        show(outputs[0], 1),
        show(outputs[1], 3),
    ]);
    assert_eq!(shown(&hosted, &[window]), [true]);

    hosted.send(vec![
        Command::Place {
            id: bridge::policy_window(window),
            rect: koke_policy::contract::Rect {
                x: 1400.0,
                y: 100.0,
                width: 200.0,
                height: 150.0,
            },
            transition: None,
        },
        Command::DeclareGroups(groups[1..].to_vec()),
    ]);
    let world = hosted.fixture.state_mut().policy_world_now();
    assert_eq!(
        world.windows[0].group,
        Some(GroupId(3)),
        "the group it goes to"
    );
    let active: Vec<_> = world.outputs.iter().map(|o| o.active_group).collect();
    assert_eq!(active, [Some(GroupId(2)), Some(GroupId(3))]);

    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("attached");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    let world = hosted.fixture.state_mut().policy_world_now();
    assert_eq!(world.windows[0].output, Some(outputs[1]), "placed");
    assert_eq!(
        shown(&hosted, &[window]),
        [true],
        "shown where it was placed"
    );
}

/// ADR-022 decision 17: the parts of a declaration kokeWM refused are told; the others are
/// taken.
#[test]
fn the_parts_of_a_declaration_refused_are_told() {
    let mut hosted = Hosted::tier2();
    let zone = |id, width| SnapZone {
        id: SnapZoneId(id),
        outputs: Vec::new(),
        trigger: SnapTrigger {
            edge: SnapEdge::Left,
            depth: 10.0,
            corner: 0.0,
            inner_edges: false,
        },
        result: SnapResult::Rect(FractionRect {
            x: 0.0,
            y: 0.0,
            width,
            height: 1.0,
        }),
        transition: None,
    };
    hosted.send(vec![Command::DeclareSnapZones(vec![
        zone(1, 0.0),
        zone(2, 0.5),
    ])]);

    let refused: Vec<_> = hosted
        .host
        .pending()
        .into_iter()
        .filter_map(|msg| match msg {
            ToPolicy::Event(Event::DeclarationsRefused(refused)) => Some(refused),
            _ => None,
        })
        .flatten()
        .map(|r| (r.kind, r.index))
        .collect();
    assert_eq!(refused, [(DeclarationKind::SnapZone, 0)]);
    assert_eq!(
        hosted.fixture.state().policy.declarations().snap_zones(),
        [zone(2, 0.5)]
    );
}

fn callback(spec: &str, n: u32) -> BindingDecl {
    BindingDecl {
        spec: spec.into(),
        action: BindingAction::Callback(CallbackId(n)),
        flags: BindingFlags::default(),
    }
}

/// Whether pressing Mod with `key` asks the host about a binding.
fn asks(hosted: &mut Hosted, key: u32) -> Option<CallbackId> {
    hosted.fixture.key_combo(&[KEY_LEFTMETA, key]);
    let asked = hosted.host.pending().into_iter().find_map(|msg| match msg {
        ToPolicy::Request(request) => Some(request),
        _ => None,
    });
    let request = asked?;
    let RequestKind::Binding { callback, pointer } = request.kind else {
        panic!("a binding: {request:?}");
    };
    assert!(pointer.is_some(), "version 2 tells where the pointer is");
    hosted.answer(&request, Reply::Commands(Vec::new()));
    Some(callback)
}

/// ADR-022 decision 15: the user hands the policy over: kokeWM's own declarations apply, the
/// host's are kept with what it declares meanwhile (a hot reload's batch), and declared again
/// when it is handed back.
#[test]
fn a_handover_keeps_the_hosts_declarations_for_when_it_is_handed_back() {
    let mut hosted = Hosted::tier2();
    hosted.send(vec![
        Command::ResetDeclarations,
        Command::SetBindings(vec![callback("Mod+B", 7)]),
        Command::DeclareSnapZones(Vec::new()),
    ]);
    assert_eq!(asks(&mut hosted, KEY_B), Some(CallbackId(7)));
    let toggle = [KEY_LEFTMETA, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_P];

    hosted.fixture.key_combo(&toggle);
    assert_eq!(asks(&mut hosted, KEY_B), None, "kokeWM's own bindings");
    assert_eq!(
        hosted.fixture.state().policy.declarations().snap_zones(),
        builtin_snap_zones()
    );
    hosted.send(vec![
        Command::ResetDeclarations,
        Command::SetBindings(vec![callback("Mod+C", 8)]),
    ]);
    assert_eq!(asks(&mut hosted, KEY_C), None, "kept, not declared");

    hosted.fixture.key_combo(&toggle);
    assert_eq!(asks(&mut hosted, KEY_C), Some(CallbackId(8)));
    assert_eq!(asks(&mut hosted, KEY_B), None);
    assert_eq!(
        hosted.fixture.state().policy.declarations().snap_zones(),
        builtin_snap_zones(),
        "the hot reload's Reset put kokeWM's zones back"
    );
}

/// ADR-022 decision 15: kokeWM gives up on the host: its own declarations apply (the groups
/// stay).
#[test]
fn give_up_puts_kokewms_own_declarations_back() {
    let mut hosted = Hosted::tier2();
    let mut client = hosted.fixture.connect().expect("a client");
    let (first, second) = grouped(&mut hosted, &mut client);
    hosted.send(vec![
        Command::SetBindings(vec![callback("Mod+B", 7)]),
        Command::DeclareSnapZones(Vec::new()),
    ]);

    hosted.fixture.state_mut().policy_given_up();

    assert_eq!(asks(&mut hosted, KEY_B), None);
    assert_eq!(
        hosted.fixture.state().policy.declarations().snap_zones(),
        builtin_snap_zones()
    );
    assert_eq!(
        shown(&hosted, &[first, second]),
        [true, false],
        "the groups stay"
    );
}

/// k = 2 (J-273; m6-stage3-freeze 6.1): a host of the first stage alone is refused at its
/// hello, as one whose versions do not meet: kokeWM cuts it, and the groups and the windows
/// they hide stay as they were (FloatingPolicy decides until a host it speaks with comes).
#[test]
fn a_host_of_the_first_stage_alone_is_refused_and_the_groups_stay() {
    let mut hosted = Hosted::tier2();
    let mut client = hosted.fixture.connect().expect("a client");
    let (first, second) = grouped(&mut hosted, &mut client);
    drop(std::mem::replace(
        &mut hosted.host,
        FakePolicy::pair().expect("a socket pair").1,
    ));
    assert!(!hosted.readable());

    let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
    hosted.conn = hosted
        .fixture
        .state_mut()
        .connect_policy(ours)
        .expect("connected");
    host.hello_in(1);
    assert!(!hosted.readable(), "the host is cut at its hello");
    assert!(host.is_closed(), "kokeWM closed the connection");
    assert!(
        !host
            .pending()
            .iter()
            .any(|m| matches!(m, ToPolicy::Welcome { .. })),
        "no welcome"
    );
    let world = hosted.fixture.state_mut().policy_world_now();
    assert_eq!(world.groups, two_groups(), "the groups stay");
    assert!(world.windows.iter().all(|w| !w.hidden_by_policy));
    assert_eq!(shown(&hosted, &[first, second]), [true, false]);
}

/// m4-stage2-freeze 7.2: kokeWM asks before it switches an output's group; an allowed switch
/// happens, a refused one does not.
#[test]
fn a_switch_of_a_group_kokewm_asks_for_is_the_hosts_to_allow() {
    let mut hosted = Hosted::tier2();
    let mut client = hosted.fixture.connect().expect("a client");
    let (first, second) = grouped(&mut hosted, &mut client);
    let output = hosted.fixture.output_id();
    let ask = |hosted: &mut Hosted| {
        hosted
            .fixture
            .state_mut()
            .ask_group_switch(output, GroupId(2), GroupSwitchCause::Expo);
        hosted.request()
    };

    let request = ask(&mut hosted);
    assert_eq!(
        request.kind,
        RequestKind::ActivateGroup {
            output: PolicyOutputId(output.0),
            group: GroupId(2),
            cause: GroupSwitchCause::Expo,
            mode: None,
        }
    );
    let refuse = ActivateGroupReply {
        allow: false,
        transition: None,
    };
    hosted.answer(&request, Reply::ActivateGroup(refuse));
    assert_eq!(shown(&hosted, &[first, second]), [true, false]);

    let request = ask(&mut hosted);
    let allow = ActivateGroupReply {
        allow: true,
        transition: None,
    };
    hosted.answer(&request, Reply::ActivateGroup(allow));
    assert_eq!(shown(&hosted, &[first, second]), [false, true]);
}

/// m4-stage2-freeze 7.2: the commands along an allowed switch apply first; when they take the
/// group away the switch does not happen and the answer is dropped. A newer request for the
/// same output wins over an older one, whose answer is dropped.
#[test]
fn a_switch_whose_group_went_or_was_asked_again_is_dropped() {
    let mut hosted = Hosted::tier2();
    let mut client = hosted.fixture.connect().expect("a client");
    let (first, second) = grouped(&mut hosted, &mut client);
    let output = hosted.fixture.output_id();
    let allow = || {
        Reply::ActivateGroup(ActivateGroupReply {
            allow: true,
            transition: None,
        })
    };

    hosted
        .fixture
        .state_mut()
        .ask_group_switch(output, GroupId(2), GroupSwitchCause::Expo);
    let request = hosted.request();
    let only_first = two_groups()[..1].to_vec();
    hosted.answer_along(&request, allow(), vec![Command::DeclareGroups(only_first)]);
    assert_eq!(hosted.dropped(), [request.seq]);
    assert_eq!(
        shown(&hosted, &[first, second]),
        [true, true],
        "group 2 went: its window is in the output's group"
    );

    hosted.send(vec![Command::DeclareGroups(two_groups())]);
    hosted
        .fixture
        .state_mut()
        .ask_group_switch(output, GroupId(2), GroupSwitchCause::Expo);
    let older = hosted.request();
    hosted
        .fixture
        .state_mut()
        .ask_group_switch(output, GroupId(1), GroupSwitchCause::Expo);
    let newer = hosted.request();
    hosted.answer(&older, allow());
    assert_eq!(hosted.dropped(), [older.seq]);
    hosted.answer(&newer, allow());
    assert_eq!(hosted.dropped(), Vec::<u64>::new());
    let world = hosted.fixture.state_mut().policy_world_now();
    assert_eq!(world.outputs[0].active_group, Some(GroupId(1)));
}

/// m4-plan E9 and E13's L2 against a host: the expo's choices are asked of the host
/// (`ActivateGroup` with the cause EXPO for a tile, `Activate` from OVERVIEW for a window
/// clicked in one), and each refusal turns the expo's closing back to the group shown; the
/// switcher asks `Activate` from SWITCHER when Alt goes up, and the window the host allows
/// shows (one its group hid).
#[test]
fn the_overview_modes_ask_the_host_and_its_refusals_turn_them_back() {
    use koke_policy::contract::ActivationSource;
    use koke_time::Clock as _;

    use crate::app::clock::MonotonicClock;
    use crate::app::overview::{Closing, Mode, Phase};

    let mut hosted = Hosted::tier2();
    hosted.fixture.bypass_trial_markers();
    let mut client = hosted.fixture.connect().expect("a client");
    let (first, second) = grouped(&mut hosted, &mut client);
    let output = hosted.fixture.output_id();
    let refused_closing_ends = |hosted: &mut Hosted| {
        assert_eq!(
            hosted.fixture.state().overview_phase(),
            Phase::Closing(Closing::Cancelled),
            "the refusal turns the closing back"
        );
        let end = MonotonicClock
            .now()
            .checked_add(std::time::Duration::from_secs(1))
            .expect("a time");
        let scene = hosted.fixture.state_mut().scene_at(output, end);
        assert!(scene.overview.is_none());
        assert_eq!(shown(hosted, &[first, second]), [true, false]);
    };

    hosted.fixture.key_combo(&[KEY_LEFTMETA, KEY_E]);
    assert_eq!(
        hosted.fixture.state().overview_shown(),
        Some((Mode::Expo, output))
    );
    hosted.fixture.key_combo(&[KEY_2]);
    let request = hosted.request();
    assert_eq!(
        request.kind,
        RequestKind::ActivateGroup {
            output: PolicyOutputId(output.0),
            group: GroupId(2),
            cause: GroupSwitchCause::Expo,
            mode: None,
        }
    );
    assert_eq!(
        hosted.fixture.state().overview_phase(),
        Phase::Closing(Closing::Chosen)
    );
    let refuse = ActivateGroupReply {
        allow: false,
        transition: None,
    };
    hosted.answer(&request, Reply::ActivateGroup(refuse));
    refused_closing_ends(&mut hosted);

    // The fixture's 1280x800 output holds the 2x1 grid at a shrink of 1250/2560, the first
    // tile's corner at (10, 204.6875): the first window's (20, 20) is drawn there.
    let opened = MonotonicClock.now();
    hosted.fixture.key_combo(&[KEY_LEFTMETA, KEY_E]);
    let open = opened
        .checked_add(std::time::Duration::from_secs(1))
        .expect("a time");
    hosted.fixture.state_mut().scene_at(output, open);
    assert_eq!(hosted.fixture.state().overview_phase(), Phase::Active);
    let shrink = 1250.0 / 2560.0;
    hosted
        .fixture
        .click(10.0 + 20.0 * shrink, 204.6875 + 20.0 * shrink);
    let request = hosted.request();
    assert_eq!(
        request.kind,
        RequestKind::Activate {
            id: bridge::policy_window(first),
            token: None,
            source: Some(ActivationSource::Overview),
            mode: None,
        }
    );
    hosted.answer(&request, Reply::Allow(false));
    refused_closing_ends(&mut hosted);

    hosted.fixture.key(KEY_LEFTALT, true);
    hosted.fixture.key_combo(&[KEY_TAB]);
    assert_eq!(
        hosted.fixture.state().overview_shown(),
        Some((Mode::Switcher, output))
    );
    hosted.fixture.key(KEY_LEFTALT, false);
    let request = hosted.request();
    assert_eq!(
        request.kind,
        RequestKind::Activate {
            id: bridge::policy_window(second),
            token: None,
            source: Some(ActivationSource::Switcher),
            mode: None,
        }
    );
    assert_eq!(
        hosted.fixture.state().overview_shown(),
        None,
        "closed at once"
    );
    hosted.answer(&request, Reply::Allow(true));
    assert_eq!(hosted.fixture.state().window_focus(), Some(second));
    assert_eq!(shown(&hosted, &[first, second]), [false, true]);
}

/// Judgment-log 148 (KM5): the user's pick the host refuses is told at INFO as the user's,
/// with no token: source overview for a window clicked in the expo, switcher for one picked
/// with Alt+Tab.
#[test]
fn a_refused_pick_is_told_at_info_with_its_source() {
    use koke_policy::contract::ActivationSource;
    use koke_time::Clock as _;
    use tracing::Level;

    use crate::app::clock::MonotonicClock;
    use crate::app::overview::{Mode, Phase};
    use crate::testkit::log_capture::{CapturedLog, capture};

    let told = |log: &CapturedLog| -> Vec<[Option<String>; 5]> {
        log.lines("an activation does nothing")
            .into_iter()
            .filter(|line| line.level == Level::INFO)
            .map(|line| {
                ["window", "source", "from_focused", "from_press", "outcome"]
                    .map(|name| line.field(name).map(str::to_owned))
            })
            .collect()
    };
    let refused = |window: WindowId, source: &str| {
        [
            format!("{window:?}"),
            source.into(),
            "false".into(),
            "false".into(),
            "Refused".into(),
        ]
        .map(Some)
    };
    let mut hosted = Hosted::tier2();
    hosted.fixture.bypass_trial_markers();
    let mut client = hosted.fixture.connect().expect("a client");
    let (first, second) = grouped(&mut hosted, &mut client);
    let output = hosted.fixture.output_id();

    // The first window's tile, as in the test above.
    let opened = MonotonicClock.now();
    hosted.fixture.key_combo(&[KEY_LEFTMETA, KEY_E]);
    let open = opened
        .checked_add(std::time::Duration::from_secs(1))
        .expect("a time");
    hosted.fixture.state_mut().scene_at(output, open);
    assert_eq!(hosted.fixture.state().overview_phase(), Phase::Active);
    let shrink = 1250.0 / 2560.0;
    hosted
        .fixture
        .click(10.0 + 20.0 * shrink, 204.6875 + 20.0 * shrink);
    let request = hosted.request();
    assert!(matches!(
        request.kind,
        RequestKind::Activate {
            source: Some(ActivationSource::Overview),
            ..
        }
    ));
    let ((), log) = capture(|| hosted.answer(&request, Reply::Allow(false)));
    assert_eq!(told(&log), [refused(first, "overview")], "{log:?}");
    let end = MonotonicClock
        .now()
        .checked_add(std::time::Duration::from_secs(1))
        .expect("a time");
    let scene = hosted.fixture.state_mut().scene_at(output, end);
    assert!(scene.overview.is_none());

    hosted.fixture.key(KEY_LEFTALT, true);
    hosted.fixture.key_combo(&[KEY_TAB]);
    assert_eq!(
        hosted.fixture.state().overview_shown(),
        Some((Mode::Switcher, output))
    );
    hosted.fixture.key(KEY_LEFTALT, false);
    let request = hosted.request();
    assert!(matches!(
        request.kind,
        RequestKind::Activate {
            source: Some(ActivationSource::Switcher),
            ..
        }
    ));
    let ((), log) = capture(|| hosted.answer(&request, Reply::Allow(false)));
    assert_eq!(told(&log), [refused(second, "switcher")], "{log:?}");
}

/// A switch an overview mode asked for, forgotten because the host took its group away before
/// it answered (m4-stage2-freeze 7.2, CP-M4-2 K4-4), is told to the mode as a refusal: the
/// expo turns back to the group the output shows instead of closing into one that went.
#[test]
fn an_overviews_switch_forgotten_with_its_group_turns_the_mode_back() {
    use crate::app::overview::{Closing, Mode, Phase};

    let mut hosted = Hosted::tier2();
    hosted.fixture.bypass_trial_markers();
    let mut client = hosted.fixture.connect().expect("a client");
    let _windows = grouped(&mut hosted, &mut client);
    let output = hosted.fixture.output_id();
    hosted.fixture.key_combo(&[KEY_LEFTMETA, KEY_E]);
    assert_eq!(
        hosted.fixture.state().overview_shown(),
        Some((Mode::Expo, output))
    );
    hosted.fixture.key_combo(&[KEY_2]);
    let request = hosted.request();
    assert!(
        matches!(
            request.kind,
            RequestKind::ActivateGroup {
                group: GroupId(2),
                ..
            }
        ),
        "{request:?}"
    );

    hosted.send(vec![Command::DeclareGroups(two_groups()[..1].to_vec())]);

    assert_eq!(
        hosted.fixture.state().overview_phase(),
        Phase::Closing(Closing::Cancelled),
        "the forgotten switch turns the closing back"
    );
}

/// m4-stage2-freeze 7.2: a request whose group went before its answer came is dropped; the
/// answer, allowed or refused, is dropped with the commands along it, and the host is told.
#[test]
fn an_answer_for_a_group_that_went_meanwhile_drops_the_commands_along_it() {
    let mut hosted = Hosted::tier2();
    let mut client = hosted.fixture.connect().expect("a client");
    let (first, _second) = grouped(&mut hosted, &mut client);
    let output = hosted.fixture.output_id();
    let only_first = two_groups()[..1].to_vec();

    for allow in [true, false] {
        hosted.send(vec![Command::DeclareGroups(two_groups())]);
        hosted
            .fixture
            .state_mut()
            .ask_group_switch(output, GroupId(2), GroupSwitchCause::Expo);
        let request = hosted.request();
        hosted.send(vec![Command::DeclareGroups(only_first.clone())]);
        let reply = Reply::ActivateGroup(ActivateGroupReply {
            allow,
            transition: None,
        });
        hosted.answer_along(&request, reply, vec![tag(first, "along")]);

        assert_eq!(hosted.dropped(), [request.seq], "allow: {allow}");
        assert_eq!(tag_of(&hosted, first), "", "allow: {allow}: not applied");
        let world = hosted.fixture.state_mut().policy_world_now();
        assert_eq!(world.outputs[0].active_group, Some(GroupId(1)));
    }
}

/// The transition of a command is chosen for its change (ADR-022 decision 8, m4-stage2-freeze
/// 7.3): a command's own wins; absent, kokeWM's configuration; NONE, at once. A size state's
/// and a minimize's change takes its choice as it happens (`app::windows::crossfade`,
/// `app::windows::visual`): nothing waits after it.
#[test]
fn a_commands_transition_is_chosen_for_its_change() {
    use crate::app::transitions::TransitionTarget;
    use koke_policy::contract::{AnimationSpec, Effect, WindowState};
    let mut hosted = Hosted::tier2();
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    let id = hosted.corners()[0].0;
    let spec = |effect| AnimationSpec {
        effect,
        duration_ms: 200,
        curve: None,
        params: None,
        user_effect: None,
    };
    hosted.send(vec![Command::SetState {
        id: bridge::policy_window(id),
        state: WindowState::Maximized,
        transition: Some(spec(Effect::None)),
    }]);
    assert_eq!(
        hosted
            .fixture
            .state()
            .transitions
            .peek(TransitionTarget::Resize(id)),
        None
    );
    hosted.send(vec![Command::SetState {
        id: bridge::policy_window(id),
        state: WindowState::Normal,
        transition: Some(spec(Effect::Unspecified)),
    }]);
    assert_eq!(
        hosted
            .fixture
            .state()
            .transitions
            .peek(TransitionTarget::Resize(id)),
        None
    );
    // A minimize takes its choice as it happens (`app::windows::visual`).
    hosted.send(vec![Command::SetMinimized {
        id: bridge::policy_window(id),
        minimized: true,
        transition: Some(spec(Effect::None)),
    }]);
    assert_eq!(
        hosted
            .fixture
            .state()
            .transitions
            .peek(TransitionTarget::Minimize(id)),
        None
    );
}

/// ADR-022 decision 9 (m4-stage2-freeze 7.3's second column): the first rule of the trigger
/// that matches the window chooses; none, kokeWM's configuration; and the rules stay while the
/// host is away.
#[test]
fn the_first_rule_that_matches_chooses_a_close() {
    use crate::app::transitions::TransitionChoice;
    use koke_policy::contract::{
        AnimationRule, AnimationSpec, AnimationTrigger, Effect, WindowMatch,
    };
    let mut hosted = Hosted::tier2();
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    let id = hosted.corners()[0].0;
    let rule = |app_id: &str, effect| AnimationRule {
        trigger: AnimationTrigger::Close,
        window_match: Some(WindowMatch {
            app_id: app_id.into(),
            roles: Vec::new(),
        }),
        spec: AnimationSpec {
            effect,
            duration_ms: 100,
            curve: None,
            params: None,
            user_effect: None,
        },
    };
    let close = |hosted: &mut Hosted| {
        hosted
            .fixture
            .state_mut()
            .transition_by_rules(AnimationTrigger::Close, id)
    };
    assert_eq!(close(&mut hosted), TransitionChoice::Configured, "no rules");
    hosted.send(vec![Command::SetAnimationRules(vec![
        rule("nothing-maps-this", Effect::Zap),
        rule("", Effect::None),
        rule("", Effect::Fade),
    ])]);
    assert_eq!(close(&mut hosted), TransitionChoice::AtOnce);

    drop(std::mem::replace(
        &mut hosted.host,
        FakePolicy::pair().expect("a socket pair").1,
    ));
    assert!(!hosted.readable());
    assert_eq!(
        close(&mut hosted),
        TransitionChoice::AtOnce,
        "kept while away"
    );
}

/// m4-stage2-freeze 7.2: a switch whose group the host takes away is forgotten then, even if
/// a later batch declares the group again before the answer comes: the answer is dropped with
/// the commands along it, and the host is told (CP-M4-2 K4-4).
#[test]
fn a_switch_whose_group_went_and_came_back_is_dropped() {
    let mut hosted = Hosted::tier2();
    let mut client = hosted.fixture.connect().expect("a client");
    let (first, _second) = grouped(&mut hosted, &mut client);
    let output = hosted.fixture.output_id();

    hosted
        .fixture
        .state_mut()
        .ask_group_switch(output, GroupId(2), GroupSwitchCause::Expo);
    let request = hosted.request();
    hosted.send(vec![Command::DeclareGroups(two_groups()[..1].to_vec())]);
    hosted.send(vec![Command::DeclareGroups(two_groups())]);
    let allow = Reply::ActivateGroup(ActivateGroupReply {
        allow: true,
        transition: None,
    });
    hosted.answer_along(&request, allow, vec![tag(first, "along")]);

    assert_eq!(hosted.dropped(), [request.seq]);
    assert_eq!(tag_of(&hosted, first), "", "not applied");
    let world = hosted.fixture.state_mut().policy_world_now();
    assert_eq!(world.outputs[0].active_group, Some(GroupId(1)));
}

/// The compatibility matrix's third case (ADR-022's addenda of M4's stage 2 and M6's stage 3;
/// m6-stage3-freeze 6.2's (iii)): hosts of stage 3, then 2, then 3 in one session. The groups
/// stay through each (decision 15), and the window a group hid stays hidden in its group, with
/// its tag, each host welcomed with it there; no surface enters or leaves an output meanwhile
/// (CP-M4-4 R5-6), and the last host's switch shows it.
#[test]
fn hosts_of_stages_3_then_2_then_3_lose_no_hidden_window() {
    let mut hosted = Hosted::tier2();
    let mut client = hosted.fixture.connect().expect("a client");
    let (first, second) = grouped(&mut hosted, &mut client);
    hosted.send(vec![tag(first, "ws=0,0"), tag(second, "ws=1,0")]);
    let reconnect = |hosted: &mut Hosted, version: u32| {
        drop(std::mem::replace(
            &mut hosted.host,
            FakePolicy::pair().expect("a socket pair").1,
        ));
        assert!(!hosted.readable());
        assert_eq!(
            shown(hosted, &[first, second]),
            [true, false],
            "hidden while no host is there"
        );
        let (ours, host) = FakePolicy::pair().expect("a socket pair");
        hosted.host = host;
        hosted.version = version;
        hosted.connect(ours)
    };
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    let entered = client.output_events();

    for version in [3, 2, 3] {
        let welcomed = reconnect(&mut hosted, version);
        assert_eq!(welcomed.groups, two_groups(), "stage {version}: the groups");
        let in_groups: Vec<Option<GroupId>> = welcomed.windows.iter().map(|w| w.group).collect();
        assert_eq!(in_groups, [Some(GroupId(1)), Some(GroupId(2))]);
        assert!(welcomed.windows.iter().all(|w| !w.hidden_by_policy));
        let tags: Vec<&str> = welcomed.windows.iter().map(|w| w.tag.as_str()).collect();
        assert_eq!(tags, ["ws=0,0", "ws=1,0"]);
        assert_eq!(shown(&hosted, &[first, second]), [true, false]);
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            client.output_events(),
            entered,
            "stage {version}: no surface entered or left an output"
        );
    }

    let output = PolicyOutputId(hosted.fixture.output_id().0);
    hosted.send(vec![Command::ActivateGroup {
        output,
        group: GroupId(2),
        transition: None,
    }]);
    assert_eq!(shown(&hosted, &[first, second]), [false, true]);
}

/// m4-plan E12 (m4-stage2-freeze 7.2): let go, the cube asks the host to show the group of
/// the face it turned to, with the cause CUBE, and waits for the answer even once it came
/// forward; a refusal turns it back to the group the output shows, which it still shows, and
/// it closes once it came forward again.
#[test]
fn a_cube_the_host_refuses_turns_back_to_the_group_shown() {
    use std::time::Duration;

    use koke_time::Clock as _;

    use crate::app::clock::MonotonicClock;
    use crate::app::clock::pinned::Pin;
    use crate::app::overview::Mode;
    use crate::app::trial::{TrialPlace, Trials};
    use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTALT};

    let later = |ms: u64| {
        MonotonicClock
            .now()
            .checked_add(Duration::from_millis(ms))
            .expect("a time")
    };
    // The frames' times are counted from now: a stalled test must not turn the cube further.
    let _clock = Pin::at(MonotonicClock.now());
    let mut hosted = Hosted::tier2();
    hosted
        .fixture
        .state_mut()
        .start_effects(Trials::open(TrialPlace {
            state: None,
            bypass: true,
            build: None,
        }));
    let mut client = hosted.fixture.connect().expect("a client");
    let (first, second) = grouped(&mut hosted, &mut client);
    let output = hosted.fixture.output_id();
    hosted.fixture.pointer_at(400.0, 300.0);
    hosted.fixture.key(KEY_LEFTALT, true);
    hosted.fixture.key(KEY_LEFTCTRL, true);
    hosted.fixture.button(BTN_LEFT, true);
    assert_eq!(
        hosted.fixture.state().overview_shown(),
        Some((Mode::Cube, output))
    );
    // Two groups: a prism of two faces back to back; 160 pixels turn it 3.2 radians.
    hosted.fixture.pointer_by(-160.0, 0.0);
    hosted.fixture.button(BTN_LEFT, false);
    let request = hosted.request();
    assert_eq!(
        request.kind,
        RequestKind::ActivateGroup {
            output: PolicyOutputId(output.0),
            group: GroupId(2),
            cause: GroupSwitchCause::Cube,
            mode: None,
        }
    );
    let waiting = hosted.fixture.state_mut().scene_at(output, later(600));
    assert!(waiting.cube.is_some(), "it waits for the answer");

    let refuse = ActivateGroupReply {
        allow: false,
        transition: None,
    };
    hosted.answer(&request, Reply::ActivateGroup(refuse));
    assert_eq!(shown(&hosted, &[first, second]), [true, false]);
    let back = hosted.fixture.state_mut().scene_at(output, later(100));
    assert!(back.cube.is_some(), "it turns back");
    let closed = hosted.fixture.state_mut().scene_at(output, later(1000));
    assert!(closed.cube.is_none());
    assert_eq!(hosted.fixture.state().overview_shown(), None);
}

/// J-1293 (ADR-022 decision 15): kokeWM counts the policy hosts' connections and their
/// Resets in its log alone, one INFO line for each: a host welcomed, a batch that resets the
/// declarations; nothing else of a generation is told or kept.
#[test]
fn the_connections_and_the_resets_are_counted_in_the_log() {
    use tracing::Level;

    use crate::testkit::log_capture::capture;

    let ((), log) = capture(|| {
        let mut hosted = Hosted::tier2();
        hosted.send(vec![Command::ResetDeclarations]);
        hosted.send(vec![
            Command::ResetDeclarations,
            Command::DeclareGroups(two_groups()),
        ]);
        drop(std::mem::replace(
            &mut hosted.host,
            FakePolicy::pair().expect("a socket pair").1,
        ));
        assert!(!hosted.readable());
        let (ours, host) = FakePolicy::pair().expect("a socket pair");
        hosted.host = host;
        hosted.connect(ours);
        hosted.send(vec![Command::ResetDeclarations]);
    });
    let counted = |message: &str| -> Vec<(String, String)> {
        log.lines(message)
            .iter()
            .map(|line| {
                assert_eq!(line.level, Level::INFO, "{line:?}");
                (
                    line.field("connections").unwrap_or_default().to_owned(),
                    line.field("resets").unwrap_or_default().to_owned(),
                )
            })
            .collect()
    };
    let pair = |c: &str, r: &str| (c.to_owned(), r.to_owned());
    assert_eq!(
        counted("a policy host was welcomed"),
        [pair("1", "0"), pair("2", "2")]
    );
    assert_eq!(
        counted("the policy host reset its declarations"),
        [pair("1", "1"), pair("1", "2"), pair("2", "3")]
    );
}

#[test]
fn a_stage_six_switch_can_warp_onto_the_new_group_in_the_same_batch() {
    use koke_policy::contract::Point;
    let mut hosted = Hosted::speaking(
        super::Fixture::new().unwrap(),
        super::RemoteLimits::default(),
        6,
    );
    let mut client = hosted.fixture.connect().unwrap();
    let (first, second) = grouped(&mut hosted, &mut client);
    hosted.fixture.pointer_at(10.0, 10.0);
    hosted.host.pending();
    hosted.send(vec![
        Command::ActivateGroup {
            output: PolicyOutputId(hosted.fixture.output_id().0),
            group: GroupId(2),
            transition: None,
        },
        Command::WarpCursor(Point { x: 310.0, y: 310.0 }),
    ]);
    assert_eq!(shown(&hosted, &[first, second]), [false, true]);
    let hovers: Vec<_> = hosted
        .host
        .pending()
        .into_iter()
        .filter_map(|m| match m {
            ToPolicy::Event(Event::PointerHover { window, cause, .. }) => Some((window, cause)),
            _ => None,
        })
        .collect();
    assert_eq!(
        hovers,
        [(
            Some(bridge::policy_window(second)),
            koke_policy::contract::HoverCause::Scene
        )]
    );
}

#[test]
fn a_switch_on_another_output_releases_the_unfocused_windows_constraint_before_warping() {
    switch_and_warp(1);
}

#[test]
fn a_switch_on_the_same_output_releases_the_hidden_windows_constraint_before_warping() {
    switch_and_warp(0);
}

fn switch_and_warp(destination: usize) {
    use crate::testkit::client::{ConstraintEvent, ConstraintLifetime};
    use koke_policy::contract::Point;

    for lock in [true, false] {
        let mut hosted = Hosted::speaking(
            super::Fixture::two_outputs().unwrap(),
            super::RemoteLimits::default(),
            6,
        );
        let mut client = hosted.fixture.connect().unwrap();
        let game = hosted.map_placed(&mut client, 0.0, 0.0);
        let center = Point {
            x: [640.0, 1920.0][destination],
            y: 400.0,
        };
        hosted.map_placed(&mut client, center.x - 10.0, center.y - 10.0);
        let corners = hosted.corners();
        let (old, new) = (corners[0].0, corners[1].0);
        let outputs = hosted.fixture.output_ids();
        let show = |i: usize, group| Command::ActivateGroup {
            output: PolicyOutputId(outputs[i].0),
            group: GroupId(group),
            transition: None,
        };
        hosted.send(vec![
            Command::DeclareGroups(numbered_groups(3)),
            Command::SetGroup {
                id: bridge::policy_window(old),
                group: Some(GroupId(1)),
            },
            Command::SetGroup {
                id: bridge::policy_window(new),
                group: Some(GroupId(3)),
            },
            show(0, 1),
            show(1, 2),
        ]);
        assert_eq!(shown(&hosted, &[old, new]), [true, false]);
        assert_eq!(hosted.fixture.state().window_focus(), Some(old));

        hosted.fixture.pointer_at(10.0, 10.0);
        let lifetime = ConstraintLifetime::Persistent;
        let (constraint, held, released) = if lock {
            (
                client.lock_pointer(game, None, lifetime).unwrap(),
                ConstraintEvent::Locked,
                ConstraintEvent::Unlocked,
            )
        } else {
            (
                client.confine_pointer(game, None, lifetime).unwrap(),
                ConstraintEvent::Confined,
                ConstraintEvent::Unconfined,
            )
        };
        hosted.fixture.roundtrip(&mut client).unwrap();
        hosted.fixture.pointer_at(11.0, 11.0);
        hosted.fixture.roundtrip(&mut client).unwrap();
        assert_eq!(client.constraint_events(constraint), [held]);

        let mut commands = vec![show(destination, 3)];
        if destination == 1 {
            commands.push(Command::Focus {
                id: bridge::policy_window(new),
            });
        }
        commands.push(Command::WarpCursor(center));
        hosted.send(commands);
        hosted.fixture.roundtrip(&mut client).unwrap();

        assert_eq!(shown(&hosted, &[old, new]), [destination == 1, true]);
        assert_eq!(hosted.fixture.state().window_focus(), Some(new));
        assert_eq!(client.constraint_events(constraint), [held, released]);
        let at = hosted.fixture.state().pointer_location();
        assert_eq!((at.x(), at.y()), (center.x, center.y));
    }
}
