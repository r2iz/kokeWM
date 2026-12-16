// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the app with a policy host of the fourth stage of the contract (m7-stage4-freeze 2, 3,
//! 6.2): the caps told at the handshake, a batch's effects applied to the declared set (E5:
//! a refused id keeps its declaration from before the batch, CX3-1; said once) and handed to
//! fx to run where a transition names them (E2), the choice of the spec that names a declared
//! effect (J-5950),
//! the declared copy written and read back, the WARN of a batch without the default
//! package, the emergency path, and a session of the third stage told nothing of the fourth.

use koke_policy::contract::{
    AnimationRule, AnimationSpec, AnimationTrigger, Command, DeclarationKind, DeclarationRefusal,
    DeclareEffect, Effect, EffectId, Event, FromPolicy, ToPolicy, UiLimits,
};

use super::{FakePolicy, Hosted};
use crate::app::declared_copy::source::EffectSource;
use crate::app::policy::declarations::effects::{DeclaredEffectSet as _, DeclaredEffects as _};
use crate::app::policy::remote::RemoteLimits;
use crate::app::transitions::TransitionChoice;
use crate::testkit::fixture::Fixture;
use crate::testkit::log_capture::capture;

/// What kokeWM says once when a batch first declares effects.
const NOT_APPLIED: &str = "the policy declared effects of version 4: kokeWM runs those its \
                           transitions name, and its built-in effects animate the rest (said once)";
/// What kokeWM warns once of each kind of command of a later version a session refused.
const REFUSED_LATER: &str =
    "refusing a command of a later version than the policy's session (warned once)";

fn hosted(version: u32) -> Hosted {
    Hosted::speaking(
        Fixture::new().expect("a fixture"),
        RemoteLimits::default(),
        version,
    )
}

/// An effect `id` fx runs (the SDK's zap sample, a close's), whose reach tells versions apart.
fn effect(id: u32, reach: f32) -> Command {
    let Command::DeclareEffect(mut declare) = sample(2, id, None) else {
        unreachable!("an effect");
    };
    declare.body.as_mut().expect("a body").reach = reach;
    Command::DeclareEffect(declare)
}

/// The events kokeWM sent the host that it has not read.
fn events(hosted: &mut Hosted) -> Vec<Event> {
    hosted
        .host
        .pending()
        .into_iter()
        .filter_map(|msg| match msg {
            ToPolicy::Event(event) => Some(event),
            _ => None,
        })
        .collect()
}

/// m7-stage4-freeze 1.7 and 2: the welcome of a session of version 4 tells the host the caps
/// of version 4's declarations as koke-policy checks them; a session of version 3 is told
/// none.
#[test]
fn the_welcome_tells_the_declarations_caps_to_version_4_alone() {
    let ui = Some(UiLimits { max_nodes: 4096 });
    for (version, declaration_limits) in [(4, Some(koke_policy::limits::announced())), (3, None)] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
        let conn = fixture.state_mut().connect_policy(ours).expect("connected");
        host.hello_in(version);
        assert!(fixture.state_mut().policy_readable(conn));
        assert_eq!(
            host.pending().into_iter().next(),
            Some(ToPolicy::Welcome {
                protocol_version: version,
                ui_limits: ui,
                declaration_limits,
            }),
            "version {version}"
        );
    }
}

/// The not-yet-applied path: a batch's effects of the right shape are taken without a
/// refusal, kokeWM says once (a kokeWM) that it does not apply them yet, and one of a wrong
/// shape is refused by its place and its id.
#[test]
fn a_host_of_version_4_declares_effects_that_are_taken_but_not_applied_yet() {
    let mut hosted = hosted(4);
    let ((), log) = capture(|| {
        hosted.send(vec![
            Command::ResetDeclarations,
            effect(1, 0.0),
            effect(2, f32::NAN),
        ]);
        hosted.send(vec![effect(3, 0.0)]);
    });
    assert_eq!(log.lines(NOT_APPLIED).len(), 1, "{log:?}");
    let refused: Vec<_> = events(&mut hosted)
        .into_iter()
        .filter_map(|event| match event {
            Event::DeclarationsRefused(refused) => Some(refused),
            _ => None,
        })
        .flatten()
        .map(|r| (r.kind, r.index, r.reason, r.declared_id))
        .collect();
    assert_eq!(
        refused,
        [(
            DeclarationKind::Effect,
            2,
            Some(DeclarationRefusal::Invalid),
            Some(2)
        )]
    );
}

/// The not-yet-applied path holds while the user handed the policy over too: a batch the host
/// sends meanwhile is held, not told, and its effects are said not applied all the same (once
/// a kokeWM), as the first batch after the hand-back would not declare them again.
#[test]
fn effects_declared_while_handed_over_are_said_not_applied_too() {
    let mut hosted = hosted(4);
    hosted.fixture.state_mut().toggle_policy_fallback();
    let ((), log) = capture(|| {
        hosted.send(vec![effect(1, 0.0)]);
        hosted.send(vec![effect(2, 0.0)]);
    });
    assert_eq!(log.lines(NOT_APPLIED).len(), 1, "{log:?}");
}

/// A rule that names a declared effect of the policy's set chooses it, with the same rule
/// without it (its built-in `effect`, here a fade) for when fx does not have it (E2); one that
/// names an effect the set does not hold is its built-in effect alone (J-5950).
#[test]
fn a_rule_that_names_a_declared_effect_chooses_it_with_its_built_in_effect() {
    let mut hosted = hosted(4);
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    let id = hosted.corners()[0].0;
    hosted.send(vec![effect(1, 0.0)]);
    let rule = |user_effect| AnimationRule {
        trigger: AnimationTrigger::Close,
        window_match: None,
        spec: AnimationSpec {
            effect: Effect::Fade,
            duration_ms: 120,
            curve: None,
            params: None,
            user_effect,
        },
    };
    let mut chosen = |user_effect| {
        hosted.send(vec![Command::SetAnimationRules(vec![rule(user_effect)])]);
        hosted
            .fixture
            .state_mut()
            .transition_by_rules(AnimationTrigger::Close, id)
    };
    let built_in = chosen(None);
    assert!(
        matches!(built_in, TransitionChoice::Declared(_)),
        "{built_in:?}"
    );
    assert_eq!(
        chosen(Some(EffectId(1))),
        TransitionChoice::UserEffect {
            effect: 1,
            otherwise: Box::new(built_in.clone()),
            timing: None,
        }
    );
    assert_eq!(chosen(Some(EffectId(2))), built_in, "not declared");
}

/// A rule that names a declared effect (`user_effect`) with the built-in `effect` none runs
/// the declared effect where fx has it, else at once.
#[test]
fn a_rule_that_names_a_declared_effect_with_no_built_in_effect_is_at_once_without_it() {
    let mut hosted = hosted(4);
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    let id = hosted.corners()[0].0;
    let spec = |effect| AnimationSpec {
        effect,
        duration_ms: 100,
        curve: None,
        params: None,
        user_effect: Some(EffectId(1)),
    };
    let rule = |effect| AnimationRule {
        trigger: AnimationTrigger::Close,
        window_match: None,
        spec: spec(effect),
    };
    hosted.send(vec![
        effect(1, 0.0),
        Command::SetAnimationRules(vec![rule(Effect::None)]),
    ]);
    assert_eq!(
        hosted
            .fixture
            .state_mut()
            .transition_by_rules(AnimationTrigger::Close, id),
        TransitionChoice::UserEffect {
            effect: 1,
            otherwise: Box::new(TransitionChoice::AtOnce),
            timing: None,
        }
    );
}

/// The SDK's effect samples (zoom 1, fade 2, zap 3, squeezimize 4) as a host sends them (the
/// wire fixture `effects-sdk`).
pub(super) fn sdk_samples() -> Vec<Command> {
    fixture_commands("effects-sdk")
}

/// The join of E5's set and E2's fx: the effects a host of the fourth stage declares are fx's
/// to run; while the policy is handed over kokeWM's own set (none) is, the hand-back gives
/// them again, and a reset forgets them.
#[test]
fn the_effects_a_host_declares_are_fx_s_to_run() {
    let mut hosted = hosted(4);
    let held = |hosted: &mut Hosted| hosted.fixture.state_mut().fx_mut().declared_ids();
    hosted.send(sdk_samples());
    let samples = held(&mut hosted);
    assert_eq!(samples, [1, 2, 3, 4]);
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert!(
        held(&mut hosted).is_empty(),
        "kokeWM's own set while handed over"
    );
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(held(&mut hosted), samples, "handed back");
    hosted.send(vec![Command::ResetDeclarations]);
    assert!(held(&mut hosted).is_empty(), "reset");
}

/// m7-stage4-freeze 2: a session of version 3 refuses a DeclareEffect as of a later version
/// (warned once a kind) and tells nothing of it; nor does it say the effects are not applied.
#[test]
fn a_host_of_version_3_is_refused_effects_and_told_nothing_of_them() {
    let mut hosted = hosted(3);
    let ((), log) = capture(|| hosted.send(vec![effect(1, 0.0), effect(2, f32::NAN)]));
    assert_eq!(log.lines(REFUSED_LATER).len(), 1, "{log:?}");
    assert!(log.lines(NOT_APPLIED).is_empty(), "{log:?}");
    assert!(
        !events(&mut hosted)
            .iter()
            .any(|e| matches!(e, Event::DeclarationsRefused(_))),
        "no refusal is told"
    );
}

/// An effect of the default package's mark that holds the copy's condition (fx runs it and
/// it comes to rest): the SDK's zoom sample, standing for the built-in zoom, as `id`.
fn default_effect(id: u32) -> Command {
    let Some(Command::DeclareEffect(mut declare)) = sdk_samples().into_iter().next() else {
        unreachable!("the zoom sample");
    };
    declare.id = EffectId(id);
    declare.default_package = true;
    declare.stands_for = Some(Effect::Zoom);
    Command::DeclareEffect(declare)
}

fn reach(hosted: &Hosted, id: u32) -> Option<f32> {
    hosted
        .fixture
        .state()
        .policy
        .declarations()
        .effects()
        .effect(EffectId(id))
        .and_then(|d| d.body.as_ref())
        .map(|b| b.reach)
}

/// CX3-1 (CP-M7-2's L2): Reset → a new A → a wrong new B: A is the new one, B stays the one
/// before the batch, and C, which the batch did not declare again, is forgotten; B's refusal
/// is told by its place and id.
#[test]
fn a_refused_id_restores_the_declaration_from_before_the_batch() {
    let mut hosted = hosted(4);
    hosted.send(vec![
        Command::ResetDeclarations,
        effect(1, 1.0),
        effect(2, 1.0),
        effect(3, 1.0),
    ]);
    let _ = events(&mut hosted);
    hosted.send(vec![
        Command::ResetDeclarations,
        effect(1, 2.0),
        effect(2, f32::NAN),
    ]);
    assert_eq!(reach(&hosted, 1), Some(2.0));
    assert_eq!(reach(&hosted, 2), Some(1.0), "B before the batch");
    assert_eq!(reach(&hosted, 3), None, "C forgotten");
    let refused: Vec<_> = events(&mut hosted)
        .into_iter()
        .filter_map(|event| match event {
            Event::DeclarationsRefused(refused) => Some(refused),
            _ => None,
        })
        .flatten()
        .map(|r| (r.index, r.declared_id))
        .collect();
    assert_eq!(refused, [(2, Some(2))]);
}

/// The SDK's sample `index` (zoom 0, fade 1, zap 2, squeezimize 3) as the effect `id`, falling
/// back to `fallback`.
fn sample(index: usize, id: u32, fallback: Option<u32>) -> Command {
    let Some(Command::DeclareEffect(mut declare)) = sdk_samples().into_iter().nth(index) else {
        unreachable!("the SDK's samples");
    };
    declare.id = EffectId(id);
    if let Some(body) = &mut declare.body {
        body.fallback = fallback.map(EffectId);
    }
    Command::DeclareEffect(declare)
}

/// What the rules choose for a window's close when the one rule's spec names `user_effect`
/// (with the built-in fade), and what a command's transition that names it chooses.
fn chosen_for(
    hosted: &mut Hosted,
    id: crate::wm::WindowId,
    user_effect: Option<u32>,
) -> (TransitionChoice, koke_policy::transition::Chosen) {
    let spec = AnimationSpec {
        effect: Effect::Fade,
        duration_ms: 120,
        curve: None,
        params: None,
        user_effect: user_effect.map(EffectId),
    };
    hosted.send(vec![Command::SetAnimationRules(vec![AnimationRule {
        trigger: AnimationTrigger::Close,
        window_match: None,
        spec: spec.clone(),
    }])]);
    let by_rules = hosted
        .fixture
        .state_mut()
        .transition_by_rules(AnimationTrigger::Close, id);
    let by_command = koke_policy::transition::by_command(
        Some(&spec),
        hosted.fixture.state().policy.declarations().effects(),
    );
    (by_rules, by_command)
}

/// CP-M7-2's L2 (m7-plan 4.9: "A is updated, B is refused (the B before and its references
/// stay), the forgotten C cannot be chosen by the rules"; J-6112): Reset → a new A → a wrong
/// new B, where the B before falls back to C, which the batch does not declare again. A is
/// the new one; B is the one before the batch, told refused; C stays as B's reference alone:
/// fx holds it (B's fallback runs it), but a rule or a command's transition that names it
/// takes its built-in effect, as for an effect never declared, while one that names B
/// chooses B.
#[test]
fn a_refused_id_keeps_its_forgotten_fallback_as_a_reference_nothing_chooses() {
    let mut hosted = hosted(4);
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    let id = hosted.corners()[0].0;
    hosted.send(vec![
        Command::ResetDeclarations,
        sample(0, 1, None),
        sample(1, 2, Some(3)),
        sample(2, 3, None),
    ]);
    let _ = events(&mut hosted);
    let reach_before = reach(&hosted, 1);
    let Command::DeclareEffect(mut new_a) = sample(0, 1, None) else {
        unreachable!("an effect");
    };
    if let Some(body) = &mut new_a.body {
        body.reach += 1.0;
    }
    let new_reach = new_a.body.as_ref().map(|b| b.reach);
    hosted.send(vec![
        Command::ResetDeclarations,
        Command::DeclareEffect(new_a),
        effect(2, f32::NAN),
    ]);
    assert_ne!(reach(&hosted, 1), reach_before);
    assert_eq!(reach(&hosted, 1), new_reach, "A is the new one");
    let refused: Vec<_> = events(&mut hosted)
        .into_iter()
        .filter_map(|event| match event {
            Event::DeclarationsRefused(refused) => Some(refused),
            _ => None,
        })
        .flatten()
        .map(|r| (r.index, r.declared_id))
        .collect();
    assert_eq!(refused, [(2, Some(2))], "B is refused");
    let effects = hosted.fixture.state().policy.declarations().effects();
    assert!(effects.declares(EffectId(2)), "the B before");
    assert!(!effects.declares(EffectId(3)), "C is no declared effect");
    assert!(effects.references_closed());
    assert_eq!(
        hosted.fixture.state_mut().fx_mut().declared_ids(),
        [1, 2, 3],
        "fx runs C where B falls back"
    );

    let (built_in, configured) = chosen_for(&mut hosted, id, None);
    let (by_rules, by_command) = chosen_for(&mut hosted, id, Some(3));
    assert_eq!(by_rules, built_in, "a rule that names C");
    assert_eq!(by_command, configured, "a command that names C");
    let (by_rules, by_command) = chosen_for(&mut hosted, id, Some(2));
    assert!(
        matches!(by_rules, TransitionChoice::UserEffect { effect: 2, .. }),
        "{by_rules:?}"
    );
    assert!(matches!(
        by_command,
        koke_policy::transition::Chosen::Declared(_)
    ));
}

/// J-6116: a batch that forgets the effect C another one B (not in the batch) falls back to
/// keeps C as B's reference alone: B stays as the policy left it and still falls back to C
/// (fx holds both), nothing is refused, and a rule that names C takes its built-in effect.
/// Once a batch forgets B too, C goes with it.
#[test]
fn forgetting_a_fallback_another_effect_names_keeps_it_as_a_reference_alone() {
    let mut hosted = hosted(4);
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    let id = hosted.corners()[0].0;
    hosted.send(vec![sample(1, 2, Some(3)), sample(2, 3, None)]);
    let _ = events(&mut hosted);
    let forget = |id: u32| {
        Command::DeclareEffect(Box::new(DeclareEffect {
            id: EffectId(id),
            body: None,
            default_package: false,
            stands_for: None,
        }))
    };
    hosted.send(vec![forget(3)]);
    assert!(
        !events(&mut hosted)
            .iter()
            .any(|e| matches!(e, Event::DeclarationsRefused(_))),
        "nothing refused"
    );
    let effects = hosted.fixture.state().policy.declarations().effects();
    assert!(effects.declares(EffectId(2)));
    assert!(!effects.declares(EffectId(3)));
    assert_eq!(hosted.fixture.state_mut().fx_mut().declared_ids(), [2, 3]);
    let (built_in, _) = chosen_for(&mut hosted, id, None);
    let (by_rules, _) = chosen_for(&mut hosted, id, Some(3));
    assert_eq!(by_rules, built_in);

    hosted.send(vec![forget(2)]);
    assert!(
        hosted
            .fixture
            .state_mut()
            .fx_mut()
            .declared_ids()
            .is_empty()
    );
}

/// The SDK's zoom sample as effect `id`, with a frame program koke-ir refuses (its shape is
/// one koke-policy takes).
fn broken(id: u32) -> Command {
    let Command::DeclareEffect(mut declare) = sample(0, id, None) else {
        unreachable!("an effect");
    };
    declare.body.as_mut().expect("a body").cases[0]
        .frame
        .code
        .truncate(10);
    Command::DeclareEffect(declare)
}

/// The policy's declaration of effect `id`.
fn declared(hosted: &Hosted, id: u32) -> Option<DeclareEffect> {
    hosted
        .fixture
        .state()
        .policy
        .declarations()
        .effects()
        .effect(EffectId(id))
        .cloned()
}

/// The effects' refusals told the host since it last read: each place, id and reason.
fn effect_refusals(hosted: &mut Hosted) -> Vec<(u32, Option<u32>, Option<DeclarationRefusal>)> {
    events(hosted)
        .into_iter()
        .filter_map(|event| match event {
            Event::DeclarationsRefused(refused) => Some(refused),
            _ => None,
        })
        .flatten()
        .filter(|r| r.kind == DeclarationKind::Effect)
        .map(|r| (r.index, r.declared_id, r.reason))
        .collect()
}

/// The fx revision of effect `id`.
fn fx_revision(hosted: &mut Hosted, id: u32) -> Option<u64> {
    hosted.fixture.state_mut().fx_mut().declared_revision(id)
}

/// CX5-2 (m7-stage4-freeze 3; 4 章の表の 3 行目, CX3-11): a batch that declares an effect
/// whose programs koke-ir refuses is told INVALID with its id, and the declaration before
/// stays: in the set, in fx (the same revision) and in the copy's now tier.
#[test]
fn a_body_koke_ir_refuses_is_told_and_the_declaration_before_stays() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut hosted = hosted(4);
    hosted.fixture.state_mut().start_declared_copy(state.path());
    hosted.send(vec![Command::ResetDeclarations, sample(0, 1, None)]);
    let _ = events(&mut hosted);
    let before = declared(&hosted, 1).expect("A");
    let revision = fx_revision(&mut hosted, 1);
    assert!(revision.is_some());
    hosted.send(vec![broken(1)]);
    assert_eq!(
        effect_refusals(&mut hosted),
        [(0, Some(1), Some(DeclarationRefusal::Invalid))]
    );
    assert_eq!(declared(&hosted, 1).as_ref(), Some(&before), "the set's");
    assert_eq!(fx_revision(&mut hosted, 1), revision, "fx's");
    assert!(written(&mut hosted, 1), "the copy written");
    let mut next = Fixture::new().expect("a fixture");
    next.state_mut().start_declared_copy(state.path());
    assert_eq!(
        next.state()
            .policy
            .declarations()
            .effects()
            .effect(EffectId(1)),
        Some(&before),
        "the copy's now tier"
    );
}

/// CX5-2: a batch held while the user handed the policy over is checked by koke-ir too: the
/// hand-back brings the declaration before back, not the one koke-ir refuses.
#[test]
fn a_body_koke_ir_refuses_while_handed_over_leaves_the_declaration_before() {
    let mut hosted = hosted(4);
    hosted.send(vec![Command::ResetDeclarations, sample(0, 1, None)]);
    let before = declared(&hosted, 1).expect("A");
    let revision = fx_revision(&mut hosted, 1);
    hosted.fixture.state_mut().toggle_policy_fallback();
    hosted.send(vec![broken(1)]);
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(declared(&hosted, 1).as_ref(), Some(&before));
    assert_eq!(fx_revision(&mut hosted, 1), revision);
}

/// CX5-2: a copy whose now tier holds a body koke-ir refuses (an earlier build wrote it) is not
/// used, as a unit: kokeWM starts on the default tier, which fx runs.
#[test]
fn a_copy_tier_holding_a_body_koke_ir_refuses_is_not_used() {
    use crate::app::declared_copy::{PLACE, format};
    use crate::app::ui::last_good::file::CopyFile;

    let unboxed = |command: Command| match command {
        Command::DeclareEffect(declare) => *declare,
        other => panic!("not an effect: {other:?}"),
    };
    let (good, wrong) = (unboxed(effect(2, 1.0)), unboxed(broken(1)));
    let default = unboxed(default_effect(3));
    let state = tempfile::tempdir().expect("a state directory");
    let file = CopyFile::open_at(state.path(), PLACE).expect("a writable directory");
    let now = format::encode_tier(&[], [&wrong, &good]).expect("framed");
    let default = format::encode_tier(&[], [&default]).expect("framed");
    file.write(&format::file(format::Tiers {
        stage: format::STAGE_4,
        now: Some(&now),
        default: Some(&default),
    }))
    .expect("written");
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().start_declared_copy(state.path());
    assert!(
        fixture.state().policy.declarations().effects().is_empty(),
        "the now tier is not used"
    );
    assert_eq!(fixture.state().effect_source().name(), "default");
    assert_eq!(fixture.state_mut().fx_mut().declared_ids(), [3]);
}

/// AU-3 (12 の 15 (a), J-6293): a host before the fourth stage welcomed while kokeWM has no
/// source of effects and its built-ins are retired leaves every transition at once and opens
/// no overview mode (CP-M7-4's AU-2): kokeWM warns of it once a session (the host's version,
/// what to check), not while the built-ins stand in or the copy holds a default tier.
#[test]
fn a_host_before_the_fourth_stage_on_the_emergency_path_is_warned_of_once() {
    use crate::app::declared_copy::source::BuiltIns;

    const AT_ONCE: &str = "a policy host before the fourth stage and no default tier in \
                           kokeWM's copy: its transitions are at once and no overview mode \
                           opens (check that `[policy] host` in config.toml names no host of \
                           an earlier tree; warned once)";
    let retired = || {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().set_built_ins(BuiltIns::Retired);
        fixture
    };
    let (mut hosted, log) = capture(|| Hosted::speaking(retired(), RemoteLimits::default(), 3));
    assert_eq!(log.lines(AT_ONCE).len(), 1, "{log:?}");
    let ((), log) = capture(|| {
        let conn = hosted.conn;
        hosted.fixture.state_mut().close_policy(conn);
        let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
        let conn = hosted
            .fixture
            .state_mut()
            .connect_policy(ours)
            .expect("connected");
        host.hello_in(3);
        assert!(hosted.fixture.state_mut().policy_readable(conn));
    });
    assert!(log.lines(AT_ONCE).is_empty(), "once a session: {log:?}");

    let ((_standing_in, _of_4), log) = capture(|| {
        (
            Hosted::speaking(
                Fixture::new().expect("a fixture"),
                RemoteLimits::default(),
                3,
            ),
            Hosted::speaking(retired(), RemoteLimits::default(), 4),
        )
    });
    assert!(log.lines(AT_ONCE).is_empty(), "{log:?}");
}

/// J-5950 with the app's set: a rule that names a declared effect chooses it; once a batch
/// forgets the effect, the rule's built-in `effect` is chosen.
#[test]
fn the_rules_choose_the_spec_naming_a_declared_effect_of_the_app_s_set() {
    use koke_policy::transition::{self, Chosen};
    let mut hosted = hosted(4);
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    let spec = AnimationSpec {
        effect: Effect::Fade,
        duration_ms: 120,
        curve: None,
        params: None,
        user_effect: Some(EffectId(1)),
    };
    let rules = vec![AnimationRule {
        trigger: AnimationTrigger::Close,
        window_match: None,
        spec: spec.clone(),
    }];
    hosted.send(vec![
        effect(1, 0.0),
        Command::SetAnimationRules(rules.clone()),
    ]);
    let chosen = |hosted: &mut Hosted| {
        let world = hosted.fixture.state_mut().policy_world_now();
        let window = world.windows.first().expect("a window").clone();
        let declarations = hosted.fixture.state().policy.declarations();
        transition::by_rules(
            AnimationTrigger::Close,
            &window,
            declarations.animation_rules(),
            declarations.effects(),
        )
    };
    assert_eq!(chosen(&mut hosted), Chosen::Declared(spec.clone()));
    hosted.send(vec![
        Command::ResetDeclarations,
        Command::SetAnimationRules(rules),
    ]);
    assert!(
        !hosted
            .fixture
            .state()
            .policy
            .declarations()
            .effects()
            .declares(EffectId(1))
    );
    assert_eq!(
        chosen(&mut hosted),
        Chosen::Animate(AnimationSpec {
            user_effect: None,
            ..spec
        })
    );
}

/// J-5964: a snap zone's transition that names a declared effect makes its DeclareSnapZones
/// version 4's: a session of version 3 refuses it whole (warned once), one of version 4 takes
/// it, and the zone's spec chooses the declared effect.
#[test]
fn a_snap_zone_naming_a_declared_effect_is_version_4_s() {
    use koke_policy::contract::{
        FractionRect, SnapEdge, SnapResult, SnapTrigger, SnapZone, SnapZoneId,
    };
    use koke_policy::transition::{self, Chosen};
    let zone = SnapZone {
        id: SnapZoneId(7),
        outputs: Vec::new(),
        trigger: SnapTrigger {
            edge: SnapEdge::Left,
            depth: 8.0,
            corner: 0.0,
            inner_edges: true,
        },
        result: SnapResult::Rect(FractionRect {
            x: 0.0,
            y: 0.0,
            width: 0.5,
            height: 1.0,
        }),
        transition: Some(AnimationSpec {
            effect: Effect::Unspecified,
            duration_ms: 200,
            curve: None,
            params: None,
            user_effect: Some(EffectId(1)),
        }),
    };
    let mut three = hosted(3);
    let ((), log) = capture(|| three.send(vec![Command::DeclareSnapZones(vec![zone.clone()])]));
    assert_eq!(log.lines(REFUSED_LATER).len(), 1, "{log:?}");
    assert!(
        three
            .fixture
            .state()
            .policy
            .declarations()
            .snap_zones()
            .iter()
            .all(|z| z.id != zone.id)
    );

    let mut four = hosted(4);
    four.send(vec![
        effect(1, 0.0),
        Command::DeclareSnapZones(vec![zone.clone()]),
    ]);
    let declarations = four.fixture.state().policy.declarations();
    let taken = declarations
        .snap_zones()
        .iter()
        .find(|z| z.id == zone.id)
        .expect("the zone taken");
    assert!(matches!(
        transition::by_command(taken.transition.as_ref(), declarations.effects()),
        Chosen::Declared(_)
    ));
}

/// The declared copy at the app (m7-plan 4.8): a batch's rules and effects are written a
/// second after it; the next kokeWM on the same state directory starts with them as the
/// policy's (the now tier), its effects coming from the declared set; a fresh state directory
/// starts on the emergency path.
#[test]
fn the_declared_copy_is_written_after_a_batch_and_read_at_the_next_start() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut hosted = hosted(4);
    hosted.fixture.state_mut().start_declared_copy(state.path());
    assert_eq!(
        hosted.fixture.state().effect_source(),
        EffectSource::Emergency
    );
    let rules = vec![AnimationRule {
        trigger: AnimationTrigger::Close,
        window_match: None,
        spec: AnimationSpec {
            effect: Effect::Fade,
            duration_ms: 120,
            curve: None,
            params: None,
            user_effect: Some(EffectId(1)),
        },
    }];
    hosted.send(vec![
        Command::ResetDeclarations,
        default_effect(1),
        effect(2, 1.0),
        Command::SetAnimationRules(rules.clone()),
    ]);
    assert_eq!(hosted.fixture.state().effect_source().name(), "declared");
    hosted.advance(1000);
    let file = state.path().join("declared").join("last-good.bin");
    for _ in 0..2000 {
        if file.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(file.exists(), "the copy written");
    hosted.advance(1000);
    drop(hosted);

    let mut next = Fixture::new().expect("a fixture");
    next.state_mut().start_declared_copy(state.path());
    let declarations = next.state().policy.declarations();
    assert_eq!(declarations.animation_rules(), rules.as_slice());
    assert!(declarations.effects().declares(EffectId(1)));
    assert!(declarations.effects().declares(EffectId(2)));
    assert_eq!(next.state().effect_source().name(), "declared");
}

/// 12 の 16's (a) (J-5570, J-5685): a batch of a host of the fourth stage that resets its
/// declarations and leaves no effect of the default package, while the copy holds no default
/// tier, is warned of once a kokeWM; a batch that declares the default package is not.
#[test]
fn a_fourth_stage_batch_without_the_default_package_is_warned_of_once() {
    const NO_DEFAULT: &str = "the policy declares no default package and kokeWM's copy holds \
                              no default tier: without a host, kokeWM's effects run at once \
                              (declare the default package; warned once)";
    let state = tempfile::tempdir().expect("a state directory");
    let mut first = hosted(4);
    first.fixture.state_mut().start_declared_copy(state.path());
    let ((), log) = capture(|| {
        first.send(vec![Command::ResetDeclarations, effect(2, 1.0)]);
        first.send(vec![Command::ResetDeclarations, effect(3, 1.0)]);
        first.send(vec![effect(4, 1.0)]);
    });
    assert_eq!(log.lines(NO_DEFAULT).len(), 1, "{log:?}");

    let other = tempfile::tempdir().expect("a state directory");
    let mut with_default = hosted(4);
    with_default
        .fixture
        .state_mut()
        .start_declared_copy(other.path());
    let ((), log) =
        capture(|| with_default.send(vec![Command::ResetDeclarations, default_effect(1)]));
    assert!(log.lines(NO_DEFAULT).is_empty(), "{log:?}");
}

/// m7-stage4-freeze 2: a host before the fourth stage, welcomed, leaves kokeWM's own effects
/// (the copy's default tier, else the emergency path): the effects the earlier host declared,
/// or the copy's now tier restored at the start, no longer apply.
#[test]
fn a_host_before_the_fourth_stage_leaves_kokewm_s_own_effects() {
    let mut hosted = hosted(4);
    hosted.send(vec![effect(1, 1.0)]);
    assert!(
        !hosted
            .fixture
            .state()
            .policy
            .declarations()
            .effects()
            .is_empty()
    );
    let conn = hosted.conn;
    hosted.fixture.state_mut().close_policy(conn);
    let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
    let conn = hosted
        .fixture
        .state_mut()
        .connect_policy(ours)
        .expect("connected");
    host.hello_in(3);
    assert!(hosted.fixture.state_mut().policy_readable(conn));
    assert!(
        hosted
            .fixture
            .state()
            .policy
            .declarations()
            .effects()
            .is_empty()
    );
}

// --- The declared copy through the moments kokeWM's own declarations apply (E5's verifier). ---

/// The writes the declared copy did.
pub(super) fn copy_writes(hosted: &Hosted) -> u64 {
    hosted
        .fixture
        .state()
        .policy
        .declared_copy
        .as_ref()
        .expect("a declared copy")
        .counts()
        .writes
}

/// Moves the clock to the copy's write, then waits (the clock still, the host's pings not
/// missed) until the copy did `writes` writes; whether it did.
pub(super) fn written(hosted: &mut Hosted, writes: u64) -> bool {
    hosted.advance(1000);
    for _ in 0..2000 {
        hosted.advance(0);
        if copy_writes(hosted) >= writes {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    false
}

/// The ids of the effects a next kokeWM on `state` starts with (the copy's now tier).
pub(super) fn next_start_effects(state: &std::path::Path) -> Vec<u32> {
    let mut next = Fixture::new().expect("a fixture");
    next.state_mut().start_declared_copy(state);
    next.state()
        .policy
        .declarations()
        .effects()
        .iter()
        .map(|e| e.id.0)
        .collect()
}

/// A host of the fourth stage on a copy of `state`, which declared effects 1 (the default
/// package's) and 2 a moment ago (the copy's write still due).
fn declared_then(state: &std::path::Path) -> Hosted {
    let mut hosted = hosted(4);
    hosted.fixture.state_mut().start_declared_copy(state);
    hosted.send(vec![
        Command::ResetDeclarations,
        default_effect(1),
        effect(2, 1.0),
    ]);
    hosted
}

/// m7-plan 4.8: a handover before the copy's write freezes the host's tiers: the copy holds
/// them, not kokeWM's own (none), and the handback brings the host's effects back.
#[test]
fn a_hand_over_before_the_write_keeps_the_host_s_tiers() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut hosted = declared_then(state.path());
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert!(
        hosted
            .fixture
            .state()
            .policy
            .declarations()
            .effects()
            .is_empty()
    );
    assert!(written(&mut hosted, 1), "the frozen tiers written");
    assert_eq!(next_start_effects(state.path()), [1, 2]);
    hosted.fixture.state_mut().toggle_policy_fallback();
    let effects = hosted.fixture.state().policy.declarations().effects();
    assert!(effects.declares(EffectId(1)) && effects.declares(EffectId(2)));
}

/// m7-plan 4.8: GiveUp before the copy's write keeps the host's tiers in it.
#[test]
fn a_give_up_before_the_write_keeps_the_host_s_tiers() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut hosted = declared_then(state.path());
    hosted.fixture.state_mut().policy_given_up();
    assert!(written(&mut hosted, 1), "the frozen tiers written");
    assert_eq!(next_start_effects(state.path()), [1, 2]);
    assert_eq!(
        hosted.fixture.state().effect_source().name(),
        "default",
        "kokeWM's own fall back to the copy's default tier"
    );
}

/// m7-plan 4.8: a host of the third stage welcomed before the copy's write keeps the earlier
/// host's tiers in it.
#[test]
fn a_third_stage_welcome_before_the_write_keeps_the_host_s_tiers() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut hosted = declared_then(state.path());
    let conn = hosted.conn;
    hosted.fixture.state_mut().close_policy(conn);
    let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
    let conn = hosted
        .fixture
        .state_mut()
        .connect_policy(ours)
        .expect("connected");
    host.hello_in(3);
    assert!(hosted.fixture.state_mut().policy_readable(conn));
    assert!(written(&mut hosted, 1), "the frozen tiers written");
    assert_eq!(next_start_effects(state.path()), [1, 2]);
}

/// m7-plan 4.8 (the now tier is what the policy declared last, as kokeWM applies it): what
/// the host declared while it was handed over applies once it is handed back, and the copy
/// holds it then, without waiting for another batch of the host's.
#[test]
fn the_declarations_handed_back_are_copied() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut hosted = declared_then(state.path());
    assert!(written(&mut hosted, 1), "the host's tiers written");
    hosted.fixture.state_mut().toggle_policy_fallback();
    hosted.send(vec![
        Command::ResetDeclarations,
        default_effect(1),
        effect(3, 1.0),
    ]);
    hosted.fixture.state_mut().toggle_policy_fallback();
    let effects = hosted.fixture.state().policy.declarations().effects();
    assert!(effects.declares(EffectId(3)) && !effects.declares(EffectId(2)));
    assert!(written(&mut hosted, 2), "the tiers handed back written");
    assert_eq!(next_start_effects(state.path()), [1, 3]);
}

/// The rule of OPEN that names effect `id`.
fn open_rule(id: u32) -> AnimationRule {
    AnimationRule {
        trigger: AnimationTrigger::Open,
        window_match: None,
        spec: AnimationSpec {
            effect: Effect::Zoom,
            duration_ms: 300,
            curve: None,
            params: None,
            user_effect: Some(EffectId(id)),
        },
    }
}

/// E4 (m7-plan 4.8, `EffectSource` on the product path): once kokeWM gives up on the host, a
/// transition is chosen with the copy's default tier (its rules and effects) and fx runs its
/// effects; a default package effect that does not come to rest is not in it. A host that
/// speaks again, of the third stage here, has its own rules (none) with the default tier's
/// effects: its built-in effects run the default ones standing for them (ADR-032 decision 13,
/// m7-plan 4.8; J-6260).
#[test]
fn the_copy_s_default_tier_chooses_while_no_host_speaks() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut hosted = hosted(4);
    hosted.fixture.state_mut().start_declared_copy(state.path());
    let Command::DeclareEffect(mut restless) = default_effect(3) else {
        unreachable!("an effect");
    };
    // A program fx does not take: not of the default tier.
    restless.body.as_mut().expect("a body").cases[0]
        .frame
        .code
        .clear();
    let fade = sdk_samples()
        .into_iter()
        .nth(1)
        .expect("the fade sample, 2");
    hosted.send(vec![
        Command::ResetDeclarations,
        default_effect(1),
        fade,
        Command::DeclareEffect(restless),
        Command::SetAnimationRules(vec![open_rule(1), open_rule(3)]),
    ]);
    assert!(written(&mut hosted, 1), "the copy written");
    let ids = |hosted: &mut Hosted| hosted.fixture.state_mut().fx_mut().declared_ids();
    assert_eq!(ids(&mut hosted), [1, 2], "the host's set, as fx takes it");
    hosted.fixture.state_mut().policy_given_up();
    let state_now = hosted.fixture.state();
    assert_eq!(state_now.effect_source().name(), "default");
    let (rules, set) = state_now.transition_declarations();
    assert_eq!(
        rules,
        [open_rule(1)].as_slice(),
        "the rule of the tier's effect"
    );
    assert!(set.declares(EffectId(1)) && !set.declares(EffectId(3)));
    assert_eq!(ids(&mut hosted), [1], "fx runs the default tier's");

    let conn = hosted.conn;
    hosted.fixture.state_mut().close_policy(conn);
    let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
    let conn = hosted
        .fixture
        .state_mut()
        .connect_policy(ours)
        .expect("connected");
    host.hello_in(3);
    assert!(hosted.fixture.state_mut().policy_readable(conn));
    let (rules, set) = hosted.fixture.state().transition_declarations();
    assert!(rules.is_empty(), "the third stage's own rules");
    assert!(set.declares(EffectId(1)), "the default tier's effects");
    hosted.fixture.state_mut().policy_due();
    assert_eq!(ids(&mut hosted), [1], "fx runs the default tier's");
}

/// The default package as a stage-4 connection of `Koke.Policy.Defaults` sends it (the wire
/// fixture `effects-default`): a reset and its six effects.
fn default_package() -> Vec<Command> {
    fixture_commands("effects-default")
}

/// The commands of the stage-4 wire fixture `name` (`testdata/tier4/<name>.frames`), as its
/// one `Commands` message holds them.
pub(super) fn fixture_commands(name: &str) -> Vec<Command> {
    let path = format!(
        "{}/../../proto/kokewm/policy/v1/testdata/tier4/{name}.frames",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut decoder = koke_policy::wire::Decoder::default();
    decoder.push(&std::fs::read(path).expect("the fixture"));
    let Ok(Some(FromPolicy::Commands(commands))) = decoder.next_message::<FromPolicy>() else {
        panic!("the fixture's commands");
    };
    commands
}

/// The whole default package as a stage-4 host's opening batch sends it when the policy
/// declares nothing of its own: `effects-default`'s reset, groups and six effects, then
/// `simulation-default`'s Wobbly and its rule, then `overview-default`'s four modes.
pub(super) fn whole_default_package() -> Vec<Command> {
    let mut batch = default_package();
    batch.extend(fixture_commands("simulation-default"));
    batch.extend(fixture_commands("overview-default"));
    batch
}

/// The looks of window `id` a fresh kokeWM on `state` (the copy's tiers; no host) draws as it
/// opens at config.toml's Wayfire effects, from 16 ms to 600 ms after its map, with the
/// built-ins `built_ins`; and the declarations the CPU watch counted frames of.
fn opening_looks(
    state: &std::path::Path,
    built_ins: crate::app::declared_copy::source::BuiltIns,
) -> (Vec<Option<crate::fx::VisualState>>, Vec<u32>) {
    use koke_time::Clock as _;

    use crate::app::presentation::{FrameId, Redraw};
    use crate::testkit::client::ShmContents;

    let mut fixture = Fixture::new().expect("a fixture");
    fixture
        .state_mut()
        .set_transition_defaults(crate::fx::TransitionDefaults::wayfire());
    fixture.state_mut().set_built_ins(built_ins);
    fixture.state_mut().start_declared_copy(state);
    let output = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .expect("mapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let start = crate::app::clock::MonotonicClock.now();
    let mut looks = Vec::new();
    for ms in (16..=600).step_by(16) {
        let target = start
            .checked_add(std::time::Duration::from_millis(ms))
            .expect("a time");
        let scene = fixture.state_mut().scene_at(output, target);
        fixture.state_mut().take_redraw();
        fixture.state_mut().output_redrawn(
            output,
            Redraw::Submitted(FrameId(target.since_origin().as_nanos() as u64)),
        );
        looks.push(scene.windows.first().and_then(|w| w.visual.clone()));
    }
    // The frame of the last target counts once the next begins.
    let _ = fixture.state_mut().scene_at(output, start);
    let counted = fixture
        .state()
        .cpu_windows()
        .iter()
        .map(|w| w.declaration.id)
        .collect();
    (looks, counted)
}

/// E4's switch to the product path (m7-plan 12 の 6, J-6272): a kokeWM that starts from a copy
/// a stage-4 host of the default package left opens a window config.toml zooms (400 ms of
/// Wayfire's circle, from a third); with the built-ins retired the default package's zoom runs
/// it (the CPU watch counts its frames), with them standing in the built-in zoom, each its size
/// and alpha on one curve over as many frames (the bit-for-bit parity of the two is fx's gate,
/// `app::effects::declared::parity_tests`: the two fixtures here open at different times).
#[test]
fn once_the_built_ins_retire_the_default_package_draws_the_configured_effects() {
    use crate::app::declared_copy::source::BuiltIns;

    let state = tempfile::tempdir().expect("a state directory");
    let mut first = hosted(4);
    first.fixture.state_mut().start_declared_copy(state.path());
    first.send(default_package());
    assert!(written(&mut first, 1), "the copy written");
    drop(first);

    let zoom = default_package()
        .into_iter()
        .find_map(|command| match command {
            Command::DeclareEffect(d) if d.stands_for == Some(Effect::Zoom) => Some(d.id.0),
            _ => None,
        })
        .expect("the default zoom");
    let (built, none) = opening_looks(state.path(), BuiltIns::StandIn);
    let (declared, counted) = opening_looks(state.path(), BuiltIns::Retired);
    assert!(none.is_empty(), "the built-in zoom: {none:?}");
    assert!(counted.contains(&zoom), "the default zoom ran: {counted:?}");
    let zooms = |looks: &[Option<crate::fx::VisualState>]| {
        looks
            .iter()
            .flatten()
            .map(|v| {
                let scale = v.drawn.width() / v.rest.width();
                assert!(
                    ((scale - 1.0 / 3.0) / (2.0 / 3.0) - v.alpha).abs() < 1e-9,
                    "{v:?}"
                );
            })
            .count()
    };
    let (b, d) = (zooms(&built), zooms(&declared));
    assert!(
        b >= 20 && b.abs_diff(d) <= 1,
        "{b} and {d} frames in motion"
    );
    assert!(declared.last().is_some_and(Option::is_none), "at rest");
}

/// S3's seam (stage 1; JOIN maps one side onto the other): the caps koke-policy checks and
/// announces for a simulation are those koke-anim's declared simulation holds, and the
/// contract's symbols are koke-anim's, in the freeze table 1.3's order.
#[test]
fn a_simulation_s_caps_and_symbols_are_one_on_both_sides() {
    use koke_anim::SimSymbol as Sim;
    use koke_policy::contract::SimulationSymbol as Wire;
    use koke_policy::{limits, simulation};

    assert_eq!(limits::MAX_SIMULATION_STEP_COST, koke_anim::STEP_COST);
    assert_eq!(limits::MAX_SIMULATION_EVENT_COST, koke_anim::EVENT_COST);
    assert_eq!(
        u32::try_from(limits::MAX_SIMULATION_SLOTS),
        Ok(koke_anim::MAX_SLOTS)
    );
    assert_eq!(f64::from(simulation::MAX_REACH), koke_anim::MAX_REACH);
    assert_eq!(simulation::MAX_SETTLE_MS, koke_anim::MAX_SETTLE_MS);
    let wire = [
        Wire::RestLeft,
        Wire::RestTop,
        Wire::RestRight,
        Wire::RestBottom,
        Wire::AnchorX,
        Wire::AnchorY,
        Wire::PointerX,
        Wire::PointerY,
        Wire::PointerVelocityX,
        Wire::PointerVelocityY,
        Wire::Dt,
        Wire::Scale,
    ];
    let names = |s: &[String]| s.join(" ");
    assert_eq!(
        names(&wire.map(|w| format!("{w:?}"))),
        names(&Sim::ALL.map(|s| format!("{s:?}")))
    );
}

// --- F's hot reload scenarios and the M6 file a stage-4 session writes. ---

/// The SDK's zoom sample (an open's) as effect `id`, its reach `reach` telling bodies apart.
fn zoom(id: u32, reach: f32) -> Command {
    let Command::DeclareEffect(mut declare) = sample(0, id, None) else {
        unreachable!("an effect");
    };
    declare.body.as_mut().expect("a body").reach = reach;
    Command::DeclareEffect(declare)
}

/// What window `id`'s latest change started in fx.
fn started(hosted: &Hosted, id: crate::wm::WindowId) -> crate::fx::Started {
    hosted.fixture.state().fx().started(id)
}

/// m7-plan 4.9 (F's hot reload scenarios): a saving hot reload's batch (a reset, the open's
/// effect again with another body, its rule) while a window opens leaves that opening on the
/// revision it started with; the next window opens on the new one.
#[test]
fn a_reload_batch_mid_open_leaves_the_opening_on_its_revision() {
    use crate::fx::Started;

    let mut hosted = hosted(4);
    hosted.fixture.bypass_trial_markers();
    let generation = |reach| {
        vec![
            Command::ResetDeclarations,
            zoom(1, reach),
            Command::SetAnimationRules(vec![open_rule(1)]),
        ]
    };
    hosted.send(generation(1.0));
    let first = fx_revision(&mut hosted, 1).expect("fx runs it");
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    let a = hosted.corners()[0].0;
    assert_eq!(
        started(&hosted, a),
        Started::Declared {
            effect: 1,
            revision: first
        }
    );

    hosted.send(generation(2.0));
    let second = fx_revision(&mut hosted, 1).expect("fx runs it");
    assert_ne!(first, second, "another body, another revision");
    assert_eq!(
        started(&hosted, a),
        Started::Declared {
            effect: 1,
            revision: first
        },
        "the opening keeps its revision"
    );
    hosted.map_placed(&mut client, 400.0, 0.0);
    let b = (hosted.corners().into_iter())
        .map(|(id, _)| id)
        .find(|id| *id != a)
        .expect("a second window");
    assert_eq!(
        started(&hosted, b),
        Started::Declared {
            effect: 1,
            revision: second
        }
    );
}

/// A decoration of the third stage: a root box that holds the client area.
pub(super) fn stage3_decoration() -> koke_policy::contract::ui::UiDecoration {
    use koke_policy::contract::ui::{UiContent, UiDecoration, UiNode, UiNodeId};
    UiDecoration {
        window_match: None,
        insets: None,
        root: UiNode {
            children: vec![UiNode {
                content: UiContent::ClientArea,
                ..UiNode::new(UiNodeId(2))
            }],
            ..UiNode::new(UiNodeId(1))
        },
        space: None,
        insets_cases: Vec::new(),
        default_package: false,
        rebuild_on: None,
    }
}

/// What the M6 copy's writer tells once of a UI with a part of the fourth stage (J-7536).
const M6_KEEPS_ITS_STAGE: &str = "a stage of the policy's UI fills with a shader: kokeWM's M6 \
                                  copy of the UI keeps its stage before (told once)";

/// m7-plan 4.8 (CX3-4, J-7416; F): the M6 copy (`<state>/ui/last-good.bin`) a stage-4 session
/// writes holds the stage-3 messages alone: its images and UI declarations of the third
/// stage, none of the fourth stage's declarations the same batch made (effects, a simulation,
/// overview modes), so that an M6 build after a rollback reads it. When the session's UI
/// then fills a node with a shader (a part of the fourth stage), the file keeps its stage
/// before (J-7536).
#[test]
fn an_m6_file_written_from_a_stage_4_session_holds_only_stage_3_messages() {
    use koke_policy::contract::ui::{UiFill, UiShaderFill, UiSlotKind, UiStyle};
    use koke_policy::contract::{UiDeclare, UiSlotId};

    let state = tempfile::tempdir().expect("a state directory");
    let file = state.path().join("ui").join("last-good.bin");
    let (mut hosted, _checker) = super::tier4_shaders::hosted(4);
    hosted
        .fixture
        .state_mut()
        .start_last_good(Some(state.path()));
    let mut batch = whole_default_package();
    batch.push(Command::UiDeclare(Box::new(UiDeclare {
        slot: koke_policy::contract::UiSlotId(1),
        kind: Some(UiSlotKind::Decoration(stage3_decoration())),
        revision: 1,
    })));
    hosted.send(batch);
    for _ in 0..400 {
        if file.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
        hosted.fixture.settle(&mut []).expect("settled");
    }
    let only_stage_3 = |bytes: &[u8]| {
        let stages = crate::app::ui::last_good::format::stages(bytes).expect("an M6 copy");
        let frames = stages.now.expect("its now stage");
        let mut decoder = koke_policy::wire::Decoder::default();
        decoder.push(frames);
        let mut commands = Vec::new();
        while let Some(message) = decoder.next_message::<FromPolicy>().expect("a message") {
            match message {
                FromPolicy::Commands(batch) => commands.extend(batch),
                FromPolicy::DeclareImage(_) => {}
                other => panic!("not an M6 copy's message: {other:?}"),
            }
        }
        assert!(!commands.is_empty());
        for command in &commands {
            assert!(
                matches!(command, Command::UiDeclare(_)) && command.version() <= 3,
                "{}",
                command.name()
            );
        }
    };
    let first = std::fs::read(&file).expect("the M6 copy written");
    only_stage_3(&first);

    let fill = {
        let kind = koke_policy::contract::ShaderKind::UiFill;
        let spirv: Vec<u8> = [0x0723_0203_u32, 0x0001_0600, 7]
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        let key = koke_policy::shader::ShaderKey::of(
            1,
            kind.wire_value(),
            &spirv,
            &crate::app::shaders::source::Sha256Key,
        );
        koke_policy::contract::DeclareShader {
            key: key.as_bytes().to_vec(),
            abi: 1,
            kind: Ok(kind),
            spirv,
        }
    };
    let key = fill.key.clone();
    super::tier4_shaders::declare(&mut hosted, fill);
    let mut shaded = stage3_decoration();
    shaded.root.style = Some(UiStyle {
        fill: Some(UiFill::Shader(UiShaderFill {
            key,
            params: Vec::new(),
            animated: false,
        })),
        ..UiStyle::default()
    });
    hosted.send(vec![Command::UiDeclare(Box::new(UiDeclare {
        slot: UiSlotId(1),
        kind: Some(UiSlotKind::Decoration(shaded)),
        revision: 2,
    }))]);
    let ui = hosted.fixture.state().policy.declarations().ui();
    assert_eq!(
        ui.slots()
            .map(|(slot, revision, _)| (slot, revision))
            .collect::<Vec<_>>(),
        [(UiSlotId(1), 2)],
        "the session's UI fills with a shader"
    );
    let mut told = false;
    for _ in 0..400 {
        let ((), log) = capture(|| {
            std::thread::sleep(std::time::Duration::from_millis(25));
            hosted.fixture.settle(&mut []).expect("settled");
        });
        if !log.lines(M6_KEEPS_ITS_STAGE).is_empty() {
            told = true;
            break;
        }
    }
    assert!(told, "the M6 copy's writer saw the shader fill");
    let kept = std::fs::read(&file).expect("the M6 copy");
    only_stage_3(&kept);
    assert_eq!(kept, first, "the M6 file keeps its stage before");
}
