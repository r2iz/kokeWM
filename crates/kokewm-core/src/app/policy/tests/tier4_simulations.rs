// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the simulations a host of the fourth stage declares (m7-plan 4.5, 4.8, 4.9;
//! m7-stage4-freeze 1.3, 2, 3): the default package's Wobbly and its rule as the C# host sends
//! them (the wire fixture `simulation-default`) taken into the set and chosen at a move's
//! start, a body koke-ir refuses told by its id with the one before kept, kokeWM's revisions,
//! a reset's forgets, the declared copy's tiers written and read back (a host before the
//! fourth stage, and none, take the copy's default tier; no copy, no wobble), and a copy of
//! the earlier M7 format read as before.

use koke_policy::contract::{
    Command, DeclarationKind, DeclarationRefusal, DeclareSimulation, Event, SimulationId, ToPolicy,
};

use super::Hosted;
use crate::app::effects::simulations::default_wobbly;
use crate::app::policy::remote::RemoteLimits;
use crate::testkit::fixture::Fixture;

fn hosted(version: u32) -> Hosted {
    Hosted::speaking(
        Fixture::new().expect("a fixture"),
        RemoteLimits::default(),
        version,
    )
}

/// The fixture's two commands: the default Wobbly and its rule.
fn wobbly() -> Vec<Command> {
    let (declare, rules) = default_wobbly::declarations();
    vec![
        Command::DeclareSimulation(Box::new(declare)),
        Command::SetSimulationRules(rules),
    ]
}

/// The default Wobbly of another body (its reach).
fn reached(reach: f32) -> Command {
    let (mut declare, _) = default_wobbly::declarations();
    declare.body.as_mut().expect("a body").reach = reach;
    Command::DeclareSimulation(Box::new(declare))
}

/// The default Wobbly whose step is no program koke-ir takes.
fn broken() -> Command {
    let (mut declare, _) = default_wobbly::declarations();
    let body = declare.body.as_mut().expect("a body");
    body.step.as_mut().expect("a step").code = b"KIR1 not a program".to_vec();
    Command::DeclareSimulation(Box::new(declare))
}

/// The declared simulations kokeWM holds, as `kokectl effects status` tells them: (id,
/// revision), and where they come from.
fn held(fixture: &Fixture) -> (Vec<(u32, u64)>, &'static str) {
    let state = fixture.state();
    (
        state
            .simulations_status()
            .into_iter()
            .map(|s| (s.id, s.revision))
            .collect(),
        state.simulation_source_name(),
    )
}

fn refusals(
    hosted: &mut Hosted,
) -> Vec<(
    DeclarationKind,
    u32,
    Option<DeclarationRefusal>,
    Option<u32>,
)> {
    hosted
        .host
        .pending()
        .into_iter()
        .filter_map(|msg| match msg {
            ToPolicy::Event(Event::DeclarationsRefused(refused)) => Some(refused),
            _ => None,
        })
        .flatten()
        .map(|r| (r.kind, r.index, r.reason, r.declared_id))
        .collect()
}

/// The C# host's opening batch's Wobbly and rule: taken without a refusal, held as the
/// policy's (kokeWM's revision 1).
#[test]
fn a_stage_4_host_s_default_wobbly_and_rule_are_held() {
    let mut hosted = hosted(4);
    assert_eq!(
        held(&hosted.fixture),
        (vec![], "declared"),
        "nothing declared"
    );
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(wobbly());
    hosted.send(batch);
    assert_eq!(refusals(&mut hosted), []);
    let set = hosted
        .fixture
        .state()
        .policy
        .declarations()
        .simulations()
        .clone();
    assert_eq!((set.len(), set.rules().len()), (1, 1));
    assert_eq!(held(&hosted.fixture), (vec![(1, 1)], "declared"));
}

/// J-6351: a body koke-ir refuses is told by its place and id (SIMULATION, INVALID) and
/// kept out of the set: the id's body before the batch stays, of its revision.
#[test]
fn a_body_koke_ir_refuses_is_told_by_its_id_and_the_one_before_stays() {
    let mut hosted = hosted(4);
    hosted.send(wobbly());
    let _ = refusals(&mut hosted);
    hosted.send(vec![reached(100.0), broken()]);
    assert_eq!(
        refusals(&mut hosted),
        [(
            DeclarationKind::Simulation,
            1,
            Some(DeclarationRefusal::Invalid),
            Some(1)
        )]
    );
    let set = hosted
        .fixture
        .state()
        .policy
        .declarations()
        .simulations()
        .clone();
    let reach = set
        .simulation(SimulationId(1))
        .and_then(|d| d.body.as_ref())
        .map(|b| b.reach);
    assert_eq!(reach, Some(2048.0), "the body before the batch");
    assert_eq!(held(&hosted.fixture).0, [(1, 1)]);
}

/// J-6354: kokeWM's revisions of a simulation's id: the same body again is the same
/// revision (a hot reload), another body the next one, and the first body declared again
/// after a forget and another body the next one still (monotone).
#[test]
fn kokewm_counts_a_simulation_s_revisions_from_its_bodies() {
    let mut hosted = hosted(4);
    hosted.send(wobbly());
    hosted.send(wobbly());
    assert_eq!(held(&hosted.fixture).0, [(1, 1)], "the same body");
    hosted.send(vec![reached(100.0)]);
    assert_eq!(held(&hosted.fixture).0, [(1, 2)], "another body");
    hosted.send(vec![Command::DeclareSimulation(Box::new(
        DeclareSimulation {
            id: SimulationId(1),
            body: None,
            default_package: false,
        },
    ))]);
    assert_eq!(held(&hosted.fixture).0, [], "forgotten");
    hosted.send(wobbly());
    assert_eq!(
        held(&hosted.fixture).0,
        [(1, 3)],
        "the first body again: the next"
    );
}

/// A reset forgets the simulations and rules the batch does not declare again.
#[test]
fn a_reset_forgets_what_the_batch_leaves_out() {
    let mut hosted = hosted(4);
    hosted.send(wobbly());
    hosted.send(vec![Command::ResetDeclarations]);
    assert!(
        hosted
            .fixture
            .state()
            .policy
            .declarations()
            .simulations()
            .is_empty()
    );
    assert_eq!(held(&hosted.fixture), (vec![], "declared"));
}

/// Waits for `fixture`'s copy to hold a default tier with a simulation, moving `hosted`'s
/// clock along.
fn default_tier_written(hosted: &mut Hosted) {
    for _ in 0..2000 {
        hosted.advance(5);
        if hosted
            .fixture
            .state()
            .policy
            .declared_copy
            .as_ref()
            .and_then(|copy| copy.default_tier())
            .is_some_and(|tier| !tier.simulations.is_empty())
        {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("no default tier of the Wobbly written");
}

/// The declared copy (m7-plan 4.8): a stage-4 host's Wobbly and rule are written in both
/// tiers; the next kokeWM on the same state directory with a host before the fourth stage
/// takes the copy's default tier's Wobbly (12 の 15 (a)), and with no host the now tier's;
/// a fresh state directory and no host: no wobble.
#[test]
fn the_copy_s_tiers_carry_the_wobbly_to_the_next_start() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut first = hosted(4);
    first.fixture.state_mut().start_declared_copy(state.path());
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(wobbly());
    first.send(batch);
    default_tier_written(&mut first);
    drop(first);

    let mut third = Fixture::new().expect("a fixture");
    third.state_mut().start_declared_copy(state.path());
    assert_eq!(
        held(&third),
        (vec![(1, 1)], "declared"),
        "the now tier with no host"
    );
    let mut third = Hosted::speaking(third, RemoteLimits::default(), 3);
    third.send(vec![Command::ResetDeclarations]);
    assert!(
        third
            .fixture
            .state()
            .policy
            .declarations()
            .simulations()
            .is_empty()
    );
    assert_eq!(
        held(&third.fixture),
        (vec![(1, 1)], "default"),
        "the default tier"
    );

    let fresh = tempfile::tempdir().expect("a state directory");
    let mut empty = Fixture::new().expect("a fixture");
    empty.state_mut().start_declared_copy(fresh.path());
    assert_eq!(held(&empty), (vec![], "none"), "no copy: no wobble");
}

/// GiveUp makes the declarations kokeWM's own: the copy's default tier's Wobbly keeps the
/// windows wobbling.
#[test]
fn after_a_give_up_the_copy_s_default_tier_keeps_the_wobble() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut hosted = hosted(4);
    hosted.fixture.state_mut().start_declared_copy(state.path());
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(wobbly());
    hosted.send(batch);
    default_tier_written(&mut hosted);
    hosted.fixture.state_mut().policy_given_up();
    assert!(
        hosted
            .fixture
            .state()
            .policy
            .declarations()
            .simulations()
            .is_empty()
    );
    assert_eq!(held(&hosted.fixture), (vec![(1, 1)], "default"));
}

/// A user's simulation (not of the default package's mark): the default Wobbly's body of
/// another reach, as id 2.
fn user_simulation() -> Command {
    let (mut declare, _) = default_wobbly::declarations();
    declare.id = SimulationId(2);
    declare.default_package = false;
    declare.body.as_mut().expect("a body").reach = 300.0;
    Command::DeclareSimulation(Box::new(declare))
}

/// How the declarations become kokeWM's own while a window wobbles (m7-stage4-freeze 3's
/// row of GiveUp, the hand-over and a Welcome of a host before the fourth stage).
#[derive(Copy, Clone, Debug)]
enum Switch {
    GiveUp,
    HandOver,
    ThirdStage,
}

/// The host is replaced by one of `version`.
fn reconnect(hosted: &mut Hosted, version: u32) {
    drop(std::mem::replace(
        &mut hosted.host,
        crate::testkit::fake_policy::FakePolicy::pair()
            .expect("a socket pair")
            .1,
    ));
    assert!(!hosted.readable());
    let (ours, host) = crate::testkit::fake_policy::FakePolicy::pair().expect("a socket pair");
    hosted.host = host;
    hosted.version = version;
    let _world = hosted.connect(ours);
}

fn switch(hosted: &mut Hosted, how: Switch) {
    match how {
        Switch::GiveUp => hosted.fixture.state_mut().policy_given_up(),
        Switch::HandOver => hosted.fixture.state_mut().toggle_policy_fallback(),
        Switch::ThirdStage => reconnect(hosted, 3),
    }
}

/// A host of the fourth stage, its copy's default tier written with the default Wobbly, that
/// has every window wobble on the user's simulation; a window of a client at the origin,
/// pressed by the pointer and moved by the client's request 60 px right (held).
fn holding_a_window_on_a_user_simulation() -> (
    Hosted,
    tempfile::TempDir,
    crate::testkit::client::TestClient,
    crate::wm::WindowId,
) {
    use koke_policy::contract::{SimulationChoice as Choice, SimulationRule};

    use crate::testkit::input_codes::BTN_LEFT;

    let state = tempfile::tempdir().expect("a state directory");
    let mut hosted = hosted(4);
    hosted.fixture.state_mut().start_declared_copy(state.path());
    let rule = |id: u32| SimulationRule {
        window_match: None,
        choice: Choice::Simulation(SimulationId(id)),
        enabled_by_config: None,
    };
    let (default, _) = default_wobbly::declarations();
    hosted.send(vec![
        Command::ResetDeclarations,
        Command::DeclareSimulation(Box::new(default)),
        user_simulation(),
        Command::SetSimulationRules(vec![rule(2), rule(1)]),
    ]);
    assert_eq!(refusals(&mut hosted), []);
    default_tier_written(&mut hosted);
    let mut client = hosted.fixture.connect().expect("a client");
    let toplevel = hosted.map_placed(&mut client, 0.0, 0.0);
    hosted.fixture.bypass_trial_markers();
    hosted.fixture.state_mut().animate_as_configured();
    let id = hosted
        .fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .next()
        .expect("the window");
    let fixture = &mut hosted.fixture;
    fixture.pointer_at(10.0, 10.0);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.request_move(toplevel).expect("a move request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_at(40.0, 10.0);
    fixture.pointer_at(70.0, 10.0);
    assert!(
        fixture.state().fx().holds(id),
        "held, on the user's simulation"
    );
    assert_eq!(
        held(fixture),
        (vec![(1, 1), (2, 1)], "declared"),
        "the policy's set"
    );
    (hosted, state, client, id)
}

/// Whether window `id` comes to rest within 400 frames of 16 ms.
fn comes_to_rest(fixture: &mut Fixture, id: crate::wm::WindowId) -> bool {
    use koke_time::Clock as _;
    let output = fixture.output_id();
    let mut t = crate::app::clock::MonotonicClock.now();
    for _ in 0..400 {
        t = t
            .checked_add(std::time::Duration::from_millis(16))
            .expect("a time");
        fixture.state_mut().fx_mut().begin_frame(output, t);
        if !fixture.state().fx().wobbles(id) {
            return true;
        }
    }
    false
}

/// CX8-3 (m7-stage4-freeze 3's row: the simulations go on until they rest): a window
/// wobbling on a user's simulation, which the copy's default tier does not hold, as kokeWM's
/// own declarations come to apply (GiveUp, the hand-over, a host of the third stage): once
/// dropped, it goes on wobbling and rests; still held, the move goes on wobbling on it.
#[test]
fn a_user_simulation_under_way_goes_on_until_it_rests_as_the_source_switches() {
    use crate::testkit::input_codes::BTN_LEFT;
    for how in [Switch::GiveUp, Switch::HandOver, Switch::ThirdStage] {
        for dropped in [true, false] {
            let (mut hosted, _state, _client, id) = holding_a_window_on_a_user_simulation();
            if dropped {
                hosted.fixture.button(BTN_LEFT, false);
            }
            switch(&mut hosted, how);
            assert_eq!(
                held(&hosted.fixture),
                (vec![(1, 1)], "default"),
                "{how:?}: the copy's default tier"
            );
            assert!(
                hosted.fixture.state().fx().wobbles(id),
                "{how:?}, dropped {dropped}: it goes on wobbling"
            );
            if !dropped {
                hosted.fixture.pointer_at(100.0, 10.0);
                hosted.fixture.pointer_at(130.0, 10.0);
                assert!(
                    hosted.fixture.state().fx().holds(id),
                    "{how:?}: the move goes on wobbling on the user's simulation"
                );
                hosted.fixture.button(BTN_LEFT, false);
            }
            assert!(
                comes_to_rest(&mut hosted.fixture, id),
                "{how:?}, dropped {dropped}: it rests"
            );
        }
    }
}

/// CX8-4 (J-6485 for an empty set): a host of the fourth stage that declares no simulation
/// (`WithoutDefaultPackage()`: a reset and no rule) goes down without a GiveUp: the policy's
/// last set holds while it is away (none: no wobble), not the copy's default tier written
/// earlier.
#[test]
fn a_stage_4_host_s_empty_set_holds_while_it_is_away() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut hosted = hosted(4);
    hosted.fixture.state_mut().start_declared_copy(state.path());
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(wobbly());
    hosted.send(batch);
    default_tier_written(&mut hosted);
    let mut client = hosted.fixture.connect().expect("a client");
    let _toplevel = hosted.map_placed(&mut client, 0.0, 0.0);
    hosted.fixture.state_mut().animate_as_configured();
    let id = hosted
        .fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .next()
        .expect("the window");
    hosted.send(vec![
        Command::ResetDeclarations,
        Command::SetSimulationRules(Vec::new()),
    ]);
    assert_eq!(held(&hosted.fixture), (vec![], "declared"), "none declared");
    drop(std::mem::replace(
        &mut hosted.host,
        crate::testkit::fake_policy::FakePolicy::pair()
            .expect("a socket pair")
            .1,
    ));
    assert!(!hosted.readable(), "the host is gone");
    assert_eq!(
        held(&hosted.fixture),
        (vec![], "declared"),
        "the policy's last set while the host is away"
    );
    assert!(
        matches!(
            hosted.fixture.state().simulation_choice(id),
            crate::fx::SimulationChoice::None
        ),
        "a drag does not wobble"
    );
}

/// CX8-3 after the switch: a host of the third stage welcomed while a window wobbles on a
/// user's simulation sends its first batch (animation rules: the declarations' generation
/// moves). The batch forgets nothing the window runs: it goes on until it rests, and a move
/// going on keeps its pick (m7-stage4-freeze 3's row).
#[test]
fn a_batch_after_the_switch_leaves_the_simulation_under_way_alone() {
    use koke_policy::contract::{AnimationRule, AnimationSpec, AnimationTrigger, Effect};

    use crate::testkit::input_codes::BTN_LEFT;
    let at_once = AnimationRule {
        trigger: AnimationTrigger::State,
        window_match: None,
        spec: AnimationSpec {
            effect: Effect::None,
            duration_ms: 0,
            curve: None,
            params: None,
            user_effect: None,
        },
    };
    for dropped in [true, false] {
        let (mut hosted, _state, _client, id) = holding_a_window_on_a_user_simulation();
        if dropped {
            hosted.fixture.button(BTN_LEFT, false);
        }
        switch(&mut hosted, Switch::ThirdStage);
        let generation = hosted.fixture.state().policy.declarations().generation();
        hosted.send(vec![Command::SetAnimationRules(vec![at_once.clone()])]);
        assert_ne!(
            hosted.fixture.state().policy.declarations().generation(),
            generation,
            "the batch moved the generation"
        );
        assert_eq!(held(&hosted.fixture), (vec![(1, 1)], "default"));
        assert!(
            hosted.fixture.state().fx().wobbles(id),
            "dropped {dropped}: it goes on wobbling after the third stage's batch"
        );
        if !dropped {
            hosted.fixture.pointer_at(100.0, 10.0);
            hosted.fixture.pointer_at(130.0, 10.0);
            assert!(
                hosted.fixture.state().fx().holds(id),
                "the move goes on wobbling on the user's simulation"
            );
            hosted.fixture.button(BTN_LEFT, false);
        }
        assert!(
            comes_to_rest(&mut hosted.fixture, id),
            "dropped {dropped}: it rests"
        );
    }
}
