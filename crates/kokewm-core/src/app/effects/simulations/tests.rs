// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the declared simulations in the app (m7-plan 4.5, 4.11; S3, S4): the rule picked as a
//! move starts (the first that matches, `enabled_by_config` read live, a stopped simulation
//! read as none), the product path's switch (the built-in wobbly retired: no declared
//! simulation, no wobble), a simulation forgotten or replaced resting its windows, the CPU
//! watch on a slow declared step on four windows as `kokectl effects status` tells it, the
//! catch-up cap after a stall, and a rule's continuing MOVE effect.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_policy::contract::{
    DeclareSimulation, EffectId, SimulationChoice as RuleChoice, SimulationId, SimulationRule,
    WindowMatch,
};
use koke_time::{Clock as _, MonoTime};

use super::default_wobbly;
use crate::app::clock::MonotonicClock;
use crate::app::policy::bridge::Effect;
use crate::app::policy::declarations::simulations::SimulationSet;
use crate::fx::{CpuMeter, SimulationChoice};
use crate::testkit::client::TestClient;
use crate::testkit::fixture::Fixture;
use crate::testkit::log_capture::capture;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

const CPU_STOPPED: &str = "the CPU watch stopped a declared simulation for the session: its \
                           windows rest and the rules that name it read as none (said once a \
                           stop)";

fn rect(x: f64, y: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(64.0, 48.0).expect("a size")).expect("a rectangle")
}

fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// A fixture of `n` windows placed in a row, its markers bypassed and its effects as
/// configured; the windows.
fn windows(n: usize) -> (Fixture, TestClient, Vec<WindowId>) {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    let mut client = fixture.connect().expect("a client");
    for _ in 0..n {
        fixture.map_toplevel(&mut client).expect("a toplevel");
    }
    let ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
    for (i, &id) in ids.iter().enumerate() {
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, rect(100.0 * i as f64, 100.0))));
    }
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.state_mut().animate_as_configured();
    (fixture, client, ids)
}

/// The user drags window `id` (resting at `x`, 100) 200 px right with the pointer and lets
/// go.
fn drag(fixture: &mut Fixture, x: f64) {
    use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTMETA};
    fixture.key(KEY_LEFTMETA, true);
    fixture.pointer_at(x + 10.0, 110.0);
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_LEFTMETA, false);
    for i in 1..=8 {
        fixture.pointer_at(x + 10.0 + 25.0 * f64::from(i), 110.0);
    }
    fixture.button(BTN_LEFT, false);
}

/// The policy's declared simulations are `set`, as a batch of a host of the fourth stage
/// declares them (the set stays the policy's, empty too: a forget is no switch of source),
/// and the app follows them.
fn declare(fixture: &mut Fixture, set: SimulationSet) {
    let state = fixture.state_mut();
    let declarations = state.policy.declarations_mut();
    declarations.fourth_stage_declared();
    declarations.declare_simulations(set);
    state.follow_declared_simulations();
}

fn rule(window_match: Option<WindowMatch>, choice: RuleChoice) -> SimulationRule {
    SimulationRule {
        window_match,
        choice,
        enabled_by_config: None,
    }
}

fn app(id: &str) -> Option<WindowMatch> {
    Some(WindowMatch {
        app_id: id.into(),
        roles: Vec::new(),
    })
}

/// The default Wobbly with `rules`.
fn wobbly_with(rules: Vec<SimulationRule>) -> SimulationSet {
    let (declare, _) = default_wobbly::declarations();
    SimulationSet::of([Arc::new(declare)], rules)
}

/// The default Wobbly of another body (its reach), so of another revision.
fn other_wobbly() -> SimulationSet {
    let (mut declare, rules) = default_wobbly::declarations();
    declare.body.as_mut().expect("a body").reach = 400.0;
    SimulationSet::of([Arc::new(declare)], rules)
}

fn declared(choice: &SimulationChoice) -> Option<(u32, u64)> {
    match choice {
        SimulationChoice::Declared(sim) => Some((sim.id, sim.revision)),
        _ => None,
    }
}

/// The product path's switch (choice (b), J-6472): the built-in wobbly is retired. With no
/// declared simulation (no host, no copy) a dragged window moves without wobbling, though
/// config.toml's `[effects.wobbly]` is on.
#[test]
fn with_no_declared_simulation_a_dragged_window_moves_without_wobbling() {
    let (mut fixture, _client, ids) = windows(1);
    assert!(fixture.state().config().effects.wobbly.enabled);
    assert!(matches!(
        fixture.state().simulation_choice(ids[0]),
        SimulationChoice::None
    ));
    drag(&mut fixture, 0.0);
    assert!(!fixture.state().fx().wobbles(ids[0]), "no wobble");
}

/// The default package's Wobbly and its rule (every window while `effects.wobbly.enabled`):
/// a dragged window wobbles on the declared simulation, of kokeWM's revision 1, until it
/// rests where it was dropped.
#[test]
fn the_default_wobbly_s_rule_has_a_dragged_window_wobble_on_the_declared_simulation() {
    let (mut fixture, _client, ids) = windows(1);
    fixture.state_mut().hold_the_default_wobbly();
    assert_eq!(
        declared(&fixture.state().simulation_choice(ids[0])),
        Some((1, 1))
    );
    drag(&mut fixture, 0.0);
    assert!(fixture.state().fx().wobbles(ids[0]), "it wobbles");
    let output = fixture.output_id();
    let mut t = MonotonicClock.now();
    for _ in 0..400 {
        t = after(t, 16);
        fixture.state_mut().fx_mut().begin_frame(output, t);
        if !fixture.state().fx().wobbles(ids[0]) {
            break;
        }
    }
    assert!(!fixture.state().fx().wobbles(ids[0]), "it rests");
}

/// J-5555: config.toml's `effects.wobbly.enabled = false` skips the default rule (no wobble,
/// with or without a host), read live: a reload that turns it on again wobbles the next move.
#[test]
fn effects_wobbly_enabled_false_skips_the_rule_live_on_a_reload() {
    let (mut fixture, _client, ids) = windows(1);
    fixture.state_mut().hold_the_default_wobbly();
    let mut config = fixture.state().config().clone();
    config.effects.wobbly.enabled = false;
    fixture.state_mut().use_config(config.clone());
    assert!(matches!(
        fixture.state().simulation_choice(ids[0]),
        SimulationChoice::None
    ));
    drag(&mut fixture, 0.0);
    assert!(!fixture.state().fx().wobbles(ids[0]), "no wobble");
    config.effects.wobbly.enabled = true;
    fixture.state_mut().use_config(config);
    assert_eq!(
        declared(&fixture.state().simulation_choice(ids[0])),
        Some((1, 1))
    );
}

/// The first rule that matches holds: a rule of another app is passed over, a rule of
/// nothing keeps the later rules from matching, and a rule of a simulation the set does not
/// hold (or of an effect fx does not run as a move's) reads as none.
#[test]
fn the_first_rule_that_matches_holds() {
    let (mut fixture, _client, ids) = windows(1);
    let wobble = RuleChoice::Simulation(SimulationId(1));
    for (rules, want) in [
        (
            vec![
                rule(app("org.example.other"), RuleChoice::None),
                rule(None, wobble.clone()),
            ],
            Some((1, 1)),
        ),
        (
            vec![rule(None, RuleChoice::None), rule(None, wobble.clone())],
            None,
        ),
        (
            vec![
                rule(None, RuleChoice::Simulation(SimulationId(9))),
                rule(None, wobble.clone()),
            ],
            None,
        ),
        (
            vec![
                rule(None, RuleChoice::Effect(EffectId(77))),
                rule(None, wobble.clone()),
            ],
            None,
        ),
        (Vec::new(), None),
    ] {
        declare(&mut fixture, wobbly_with(rules.clone()));
        assert_eq!(
            declared(&fixture.state().simulation_choice(ids[0])),
            want,
            "{rules:?}"
        );
    }
}

/// A simulation forgotten (a batch without its body, or its reset) or replaced by another
/// body rests the windows that run it; the same body again is the same revision, and a
/// window that runs it goes on (a hot reload of an unchanged policy); a body other than the
/// id's last is its next revision, after a forget too.
#[test]
fn a_forgotten_or_replaced_simulation_rests_its_windows_and_the_same_one_goes_on() {
    let (mut fixture, _client, ids) = windows(1);
    let id = ids[0];
    fixture.state_mut().hold_the_default_wobbly();
    drag(&mut fixture, 0.0);
    assert!(fixture.state().fx().wobbles(id));
    declare(&mut fixture, default_wobbly::set());
    assert!(
        fixture.state().fx().wobbles(id),
        "the same revision goes on"
    );
    declare(&mut fixture, other_wobbly());
    assert!(!fixture.state().fx().wobbles(id), "replaced: it rests");
    assert_eq!(
        declared(&fixture.state().simulation_choice(id)),
        Some((1, 2))
    );
    drag(&mut fixture, 200.0);
    assert!(fixture.state().fx().wobbles(id));
    declare(&mut fixture, SimulationSet::default());
    assert!(!fixture.state().fx().wobbles(id), "forgotten: it rests");
    assert!(matches!(
        fixture.state().simulation_choice(id),
        SimulationChoice::None
    ));
    declare(&mut fixture, default_wobbly::set());
    assert_eq!(
        declared(&fixture.state().simulation_choice(id)),
        Some((1, 3)),
        "the first body again after another: the next revision (monotone, J-6354)"
    );
}

/// Each measurement takes `step` of CPU time.
#[derive(Debug)]
struct Ticking {
    now: Cell<Duration>,
    step: Duration,
}

impl CpuMeter for Ticking {
    fn taken(&self) -> Duration {
        let now = self.now.get() + self.step;
        self.now.set(now);
        now
    }
}

fn ticking(us: u64) -> Rc<Ticking> {
    Rc::new(Ticking {
        now: Cell::new(Duration::ZERO),
        step: Duration::from_micros(us),
    })
}

/// Grabs window `id` resting at `rest` with the choice its rule picks, at `t`, and drags it
/// 30 px right.
fn grab_as_picked(
    fixture: &mut Fixture,
    id: WindowId,
    rest: Rect<f64, GlobalLogical>,
    t: MonoTime,
) {
    let choice = fixture.state().simulation_choice(id);
    let fx = fixture.state_mut().fx_mut();
    let at = Point::new(rest.left() + 5.0, rest.top() + 5.0);
    fx.grab(id, &choice, rest, Scale120::ONE, at, t);
    let moved = Rect::new(Point::new(rest.left() + 30.0, rest.top()), rest.size()).unwrap();
    fx.drag_to(id, moved, Scale120::ONE, after(t, 10));
}

/// m7-plan 4.11 (J-5554): the default Wobbly's step made slow (60 µs a measurement) on four
/// windows: the CPU watch stops it, WARNs once, `kokectl effects status` tells it stopped
/// (reason `cpu`) among the simulations, its windows rest and its rule reads as none; a new
/// revision (another body) wobbles again.
#[test]
fn the_cpu_watch_stops_a_slow_declared_step_on_four_windows() {
    let (mut fixture, _client, ids) = windows(4);
    fixture.state_mut().hold_the_default_wobbly();
    let output = fixture.output_id();
    let t = MonotonicClock.now();
    for (i, &id) in ids.iter().enumerate() {
        grab_as_picked(&mut fixture, id, rect(100.0 * i as f64, 100.0), t);
    }
    fixture.state_mut().fx_mut().set_cpu_meter(ticking(60));
    let ((), log) = capture(|| {
        for i in 1..=40 {
            fixture
                .state_mut()
                .fx_mut()
                .begin_frame(output, after(t, 20 + i * 7));
        }
    });
    assert_eq!(log.lines(CPU_STOPPED).len(), 1, "{log:?}");
    let status = fixture.state().simulations_status();
    assert_eq!(status.len(), 1);
    assert_eq!(
        (
            status[0].id,
            status[0].revision,
            status[0].stopped.as_deref()
        ),
        (1, 1, Some("cpu"))
    );
    assert!(
        ids.iter().all(|&id| !fixture.state().fx().wobbles(id)),
        "they rest"
    );
    assert!(matches!(
        fixture.state().simulation_choice(ids[0]),
        SimulationChoice::None
    ));
    fixture.state_mut().fx_mut().set_cpu_meter(ticking(0));
    declare(&mut fixture, other_wobbly());
    assert_eq!(
        declared(&fixture.state().simulation_choice(ids[0])),
        Some((1, 2)),
        "a new revision"
    );
    let status = fixture.state().simulations_status();
    assert_eq!(
        (status[0].revision, status[0].stopped.as_deref()),
        (2, None)
    );
}

/// m7-plan 4.11: after a stall (a frame 200 ms late), the frame's catch-up of eight windows of
/// the default Wobbly is capped at the simulations' share: the grabbed window steps first,
/// then front to back as the app stacks them, and the back windows jump to rest (counted as
/// forced rests, which `kokectl effects status` tells: J-6520).
#[test]
fn after_a_stall_the_catch_up_cap_rests_the_back_windows() {
    let (mut fixture, _client, ids) = windows(8);
    fixture.state_mut().hold_the_default_wobbly();
    let output = fixture.output_id();
    let t = MonotonicClock.now();
    for (i, &id) in ids.iter().enumerate() {
        grab_as_picked(&mut fixture, id, rect(100.0 * i as f64, 100.0), t);
        if i + 1 < ids.len() {
            fixture.state_mut().fx_mut().release(id, after(t, 11));
        }
    }
    fixture
        .state_mut()
        .fx_mut()
        .begin_frame(output, after(t, 16));
    fixture.state_mut().follow_stacking();
    fixture.state_mut().fx_mut().set_cpu_meter(ticking(40));
    fixture
        .state_mut()
        .fx_mut()
        .begin_frame(output, after(t, 216));
    let forced = fixture.state().fx().forced_rests();
    assert!(forced >= 4, "the back windows rest: {forced}");
    assert!(
        fixture.state().fx().wobbles(ids[7]),
        "the grabbed one steps"
    );
    let told = effects_status(&mut fixture);
    assert_eq!(
        told.get("forced_rests"),
        Some(&koke_ipc::Value::from(forced)),
        "`kokectl effects status` tells the forced rests: {told}"
    );
}

/// `kokectl effects status`'s answer, as JSON.
fn effects_status(fixture: &mut Fixture) -> koke_ipc::Value {
    use crate::app::deferred::AppData;
    use crate::app::ipc::{IpcTarget, answer};
    use crate::app::output_change::{OutputChange, OutputChangeError, PowerChange};
    use crate::app::services::RestartError;
    use crate::app::supervisor::{ServiceId, SupervisorError};
    use koke_ipc::{Request, Response};

    struct Asks<'a>(&'a mut crate::app::State);
    impl AppData for Asks<'_> {
        fn state_mut(&mut self) -> &mut crate::app::State {
            self.0
        }
    }
    impl IpcTarget for Asks<'_> {
        fn change_output(&mut self, _: &OutputChange) -> Result<(), OutputChangeError> {
            Err(OutputChangeError::Unsupported)
        }
        fn power_outputs(&mut self, _: &PowerChange) -> Result<(), OutputChangeError> {
            Err(OutputChangeError::Unsupported)
        }
        fn restart_service(&mut self, svc: ServiceId) -> Result<(), RestartError> {
            Err(SupervisorError::Unknown(svc).into())
        }
    }
    match answer(&mut Asks(fixture.state_mut()), Request::EffectsStatus) {
        Response::Ok(value) => value,
        other => panic!("{other:?}"),
    }
}

/// A rule's continuing MOVE effect (m7-stage4-freeze 1.3's `SimulationRule.effect`) starts as
/// the move starts, and the move holds its binding; the window does not wobble.
#[test]
fn a_rule_s_move_effect_starts_as_the_move_starts() {
    let (mut fixture, _client, ids) = windows(1);
    fixture
        .state_mut()
        .set_transition_defaults(crate::fx::TransitionDefaults::AT_ONCE);
    let spring = koke_ui::Animation::Spring(koke_ui::SpringSpec::SMOOTH);
    fixture
        .state_mut()
        .fx_mut()
        .declare_effect(crate::fx::declared::tests::continuing(spring));
    declare(
        &mut fixture,
        SimulationSet::of(
            Vec::<Arc<DeclareSimulation>>::new(),
            vec![rule(None, RuleChoice::Effect(EffectId(5)))],
        ),
    );
    use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTMETA};
    fixture.key(KEY_LEFTMETA, true);
    fixture.pointer_at(10.0, 110.0);
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_LEFTMETA, false);
    fixture.pointer_at(60.0, 110.0);
    let output = fixture.output_id();
    let rest = fixture.state().windows().rect(ids[0]).expect("a rectangle");
    let now = MonotonicClock.now();
    let visual = fixture
        .state_mut()
        .fx_mut()
        .sample(output, ids[0], rest, now);
    assert!(
        visual.rotation > 0.0,
        "the held binding turns it: {visual:?}"
    );
    assert!(!fixture.state().fx().wobbles(ids[0]));
    fixture.button(BTN_LEFT, false);
}

/// The user presses on window `id` (resting at `x`, 100) with the modifier and drags it 50 px
/// right, holding it.
fn press_and_drag(fixture: &mut Fixture, x: f64) {
    use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTMETA};
    fixture.key(KEY_LEFTMETA, true);
    fixture.pointer_at(x + 10.0, 110.0);
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_LEFTMETA, false);
    fixture.pointer_at(x + 35.0, 110.0);
    fixture.pointer_at(x + 60.0, 110.0);
}

/// A simulation forgotten while the pointer still holds its window rests the window, and the
/// drag that goes on does not start the forgotten body again (the move's pick is of a
/// declaration fx no longer holds); one replaced by another body does not either.
#[test]
fn a_simulation_forgotten_or_replaced_mid_drag_does_not_run_again_on_that_drag() {
    use crate::testkit::input_codes::BTN_LEFT;
    for replaced in [false, true] {
        let (mut fixture, _client, ids) = windows(1);
        let id = ids[0];
        fixture.state_mut().hold_the_default_wobbly();
        press_and_drag(&mut fixture, 0.0);
        assert!(fixture.state().fx().holds(id), "it wobbles, held");
        let set = if replaced {
            other_wobbly()
        } else {
            SimulationSet::default()
        };
        declare(&mut fixture, set);
        assert!(!fixture.state().fx().wobbles(id), "it rests at once");
        fixture.pointer_at(85.0, 110.0);
        fixture.pointer_at(110.0, 110.0);
        assert!(
            !fixture.state().fx().wobbles(id),
            "replaced {replaced}: the drag does not start the old body again"
        );
        fixture.button(BTN_LEFT, false);
    }
}

/// A rule's effect that fx does not run as a move's (none of that id) reads as none (J-6483),
/// as no rule does: the window's transition under way (its open animation) goes on through
/// the move.
#[test]
fn a_rule_s_effect_fx_does_not_run_leaves_the_window_s_transition_under_way() {
    use crate::fx::{EffectKind, TransitionChoice, TransitionSpec};
    use crate::testkit::input_codes::BTN_LEFT;
    for rules in [
        vec![rule(None, RuleChoice::Effect(EffectId(77)))],
        Vec::new(),
    ] {
        let (mut fixture, _client, ids) = windows(1);
        let id = ids[0];
        declare(
            &mut fixture,
            SimulationSet::of(Vec::<Arc<DeclareSimulation>>::new(), rules.clone()),
        );
        let now = MonotonicClock.now();
        let open = TransitionChoice::Animate(TransitionSpec {
            effect: EffectKind::Fade,
            duration: Duration::from_secs(60),
            curve: koke_anim::Curve::Linear,
            params: None,
        });
        fixture.state_mut().fx_mut().show(id, &open, now);
        let output = fixture.output_id();
        let rest = fixture.state().windows().rect(id).expect("a rectangle");
        let before = fixture
            .state_mut()
            .fx_mut()
            .sample(output, id, rest, after(now, 500));
        assert!(before.alpha < 0.5, "the open's fade: {before:?}");
        press_and_drag(&mut fixture, 0.0);
        let rest = fixture.state().windows().rect(id).expect("a rectangle");
        let visual = fixture
            .state_mut()
            .fx_mut()
            .sample(output, id, rest, after(now, 1_000));
        assert!(
            visual.alpha < 0.5,
            "{rules:?}: the open's fade goes on through the move: {visual:?}"
        );
        fixture.button(BTN_LEFT, false);
    }
}

/// J-6354's rule, as the effects' revisions keep it: past the cap of ids remembered, an id
/// the CPU watch stopped keeps its revision, so that a body of it declared again after more
/// than a thousand other ids is its next revision (it runs), not a revision 1 the stop
/// names.
#[test]
fn a_simulation_the_cpu_watch_stopped_keeps_its_revision_past_the_cap() {
    let (mut fixture, _client, ids) = windows(4);
    fixture.state_mut().hold_the_default_wobbly();
    let output = fixture.output_id();
    let t = MonotonicClock.now();
    for (i, &id) in ids.iter().enumerate() {
        grab_as_picked(&mut fixture, id, rect(100.0 * i as f64, 100.0), t);
    }
    fixture.state_mut().fx_mut().set_cpu_meter(ticking(60));
    for i in 1..=40 {
        fixture
            .state_mut()
            .fx_mut()
            .begin_frame(output, after(t, 20 + i * 7));
    }
    fixture.state_mut().fx_mut().set_cpu_meter(ticking(0));
    let status = fixture.state().simulations_status();
    assert_eq!(status[0].stopped.as_deref(), Some("cpu"), "{status:?}");
    let (wobbly, rules) = default_wobbly::declarations();
    for batch in 0..130u32 {
        let others = (0..8).map(|i| {
            let mut other = wobbly.clone();
            other.id = SimulationId(100 + 8 * batch + i);
            Arc::new(other)
        });
        declare(&mut fixture, SimulationSet::of(others, Vec::new()));
    }
    let mut third = wobbly.clone();
    third.body.as_mut().expect("a body").reach = 300.0;
    declare(&mut fixture, SimulationSet::of([Arc::new(third)], rules));
    let choice = fixture.state().simulation_choice(ids[0]);
    assert_eq!(
        declared(&choice),
        Some((1, 2)),
        "another body than the stopped one's: its next revision, which runs"
    );
}

/// CX8-5 (ADR-027 decision 12's gate, as `app::windows::visual`'s `admitted`): a rule's
/// continuing MOVE effect that squeezes starts through the gate as the move starts. Its first
/// use tries squeezimize (writing its trial marker), and while squeezimize may not run
/// (quarantined) the effect does not start: the window's transition under way goes on.
#[test]
fn a_rule_s_squeezing_move_effect_starts_only_through_the_gate() {
    use koke_policy::contract::{Effect as BuiltIn, EffectKind as DeclaredKind};

    use crate::app::effects::Effect as Heavy;
    use crate::app::effects::declared::default_package;
    use crate::app::policy::declarations::effects::EffectSet;
    use crate::app::trial::{BuildId, TrialPlace, TrialState, Trials};
    use crate::fx::declared::Kind;
    use crate::fx::{EffectKind, TransitionChoice, TransitionSpec};
    use crate::testkit::input_codes::BTN_LEFT;

    let trial = |fixture: &Fixture| {
        fixture
            .state()
            .effects()
            .status()
            .iter()
            .find(|s| s.effect == Heavy::Squeezimize)
            .map(|s| s.trial)
            .expect("squeezimize's status")
    };
    for quarantined in [false, true] {
        let (mut fixture, _client, ids) = windows(1);
        let id = ids[0];
        let markers = tempfile::tempdir().expect("a directory");
        fixture.state_mut().start_effects(Trials::open(TrialPlace {
            state: Some(markers.path()),
            bypass: false,
            build: BuildId::of("a1b2c3d4e5f6-000000000000-111111111111", || {
                Err(std::io::ErrorKind::NotFound.into())
            }),
        }));
        let mut squeeze = default_package::declarations()
            .into_iter()
            .find(|d| d.stands_for == Some(BuiltIn::Squeezimize))
            .expect("the default squeezimize");
        squeeze.default_package = false;
        squeeze.stands_for = None;
        squeeze.body.as_mut().expect("a body").kinds = vec![DeclaredKind::Move];
        let effect = squeeze.id;
        let state = fixture.state_mut();
        state
            .policy
            .declarations_mut()
            .declare_effects(EffectSet::of([squeeze]));
        state.follow_declared_effects();
        let off = state.shaders_off(effect.0);
        assert!(off.is_empty(), "the default squeezimize names no shader");
        assert!(state.fx().starts_declared(effect.0, Kind::Move, &off));
        declare(
            &mut fixture,
            SimulationSet::of(
                Vec::<Arc<DeclareSimulation>>::new(),
                vec![rule(None, RuleChoice::Effect(effect))],
            ),
        );
        if quarantined {
            let state = fixture.state_mut();
            assert!(state.admit_heavy(Heavy::Squeezimize, MonotonicClock.now()));
            state.effects_device_lost();
            assert!(!state.effects().may_run(Heavy::Squeezimize));
        } else {
            assert_eq!(trial(&fixture), TrialState::Untried);
        }
        let now = MonotonicClock.now();
        let open = TransitionChoice::Animate(TransitionSpec {
            effect: EffectKind::Fade,
            duration: Duration::from_secs(60),
            curve: koke_anim::Curve::Linear,
            params: None,
        });
        fixture.state_mut().fx_mut().show(id, &open, now);
        press_and_drag(&mut fixture, 0.0);
        if quarantined {
            let output = fixture.output_id();
            let rest = fixture.state().windows().rect(id).expect("a rectangle");
            let visual = fixture
                .state_mut()
                .fx_mut()
                .sample(output, id, rest, after(now, 1_000));
            assert!(
                visual.alpha < 0.5,
                "quarantined: the effect does not start, the open's fade goes on: {visual:?}"
            );
        } else {
            assert_eq!(
                trial(&fixture),
                TrialState::Trying,
                "its first use tries squeezimize"
            );
        }
        fixture.button(BTN_LEFT, false);
    }
}

/// AU-3: `kokectl effects status` tells a simulation whose every rule config.toml turns off
/// (`effects.wobbly.enabled = false`), read live, and none while a rule of it holds.
#[test]
fn a_simulation_off_by_config_is_told_with_its_value() {
    let (mut fixture, _client, _ids) = windows(1);
    fixture.state_mut().hold_the_default_wobbly();
    let off = |fixture: &Fixture| {
        let status = fixture.state().simulations_status();
        assert_eq!(status.len(), 1, "{status:?}");
        status[0].off_by_config.clone()
    };
    assert_eq!(off(&fixture), None, "on");
    let mut config = fixture.state().config().clone();
    config.effects.wobbly.enabled = false;
    fixture.state_mut().use_config(config.clone());
    assert_eq!(off(&fixture).as_deref(), Some("effects.wobbly.enabled"));
    config.effects.wobbly.enabled = true;
    fixture.state_mut().use_config(config);
    assert_eq!(off(&fixture), None, "on again");
}

/// CX7-2 = CX8-2: a window dropped while it still wobbles and moved again with a choice that
/// does not wobble (config.toml's `effects.wobbly.enabled = false` read on a reload, or a rule
/// changed to nothing) loses the mesh of the move before as the new move starts: the rest of
/// the old wobble is not carried onto the new move.
#[test]
fn a_window_moved_again_without_a_wobble_drops_the_mesh_still_wobbling() {
    use crate::testkit::input_codes::BTN_LEFT;
    for by_config in [true, false] {
        let (mut fixture, _client, ids) = windows(1);
        let id = ids[0];
        fixture.state_mut().hold_the_default_wobbly();
        drag(&mut fixture, 0.0);
        assert!(
            fixture.state().fx().wobbles(id),
            "it wobbles after the drop"
        );
        if by_config {
            let mut config = fixture.state().config().clone();
            config.effects.wobbly.enabled = false;
            fixture.state_mut().use_config(config);
        } else {
            declare(
                &mut fixture,
                wobbly_with(vec![rule(None, RuleChoice::None)]),
            );
        }
        assert!(
            matches!(
                fixture.state().simulation_choice(id),
                SimulationChoice::None
            ),
            "by config {by_config}: the next move does not wobble"
        );
        assert!(
            fixture.state().fx().wobbles(id),
            "by config {by_config}: the change leaves the wobble under way"
        );
        press_and_drag(&mut fixture, 200.0);
        assert!(
            !fixture.state().fx().wobbles(id),
            "by config {by_config}: the new move drops the old mesh"
        );
        fixture.button(BTN_LEFT, false);
    }
}

/// The control points of window `id`'s mesh at each of the frames a held drag of it draws:
/// grabbed with the default package's declared Wobbly (as its rule picks it) at rest, dragged
/// 30 px at once and 40 px more at frame 5, let go at frame 20, sixty frames 16 ms apart;
/// `lost_at` the frame before which the device is lost (`effects_device_lost`, as the
/// backends call it when the recovery records the loss). Each point as its bits; `None` once
/// the mesh rested.
fn wobble_bits(lost_at: Option<u64>) -> Vec<Option<Vec<u64>>> {
    let (mut fixture, _client, ids) = windows(1);
    let id = ids[0];
    fixture.state_mut().hold_the_default_wobbly();
    assert_eq!(
        declared(&fixture.state().simulation_choice(id)),
        Some((1, 1))
    );
    // The CPU watch reads no time: the run is the same whatever the machine's load.
    fixture.state_mut().fx_mut().set_cpu_meter(ticking(0));
    let output = fixture.output_id();
    let rest = rect(0.0, 100.0);
    // The simulations step on the clock's 1/240 s grid: the run starts on a multiple of 25 ms
    // (six of its points), so that two runs see the same steps; strictly after now, which the
    // set-up moved fx's clock to (a start at or before it would start at fx's own time).
    let now = MonotonicClock.now().since_origin().as_millis();
    let t = MonoTime::from_since_origin(Duration::from_millis(
        u64::try_from((now / 25 + 1) * 25).expect("ms within u64"),
    ));
    grab_as_picked(&mut fixture, id, rest, t);
    let mut frames = Vec::new();
    for n in 1..=60_u64 {
        let at = after(t, 10 + 16 * n);
        if lost_at == Some(n) {
            fixture.state_mut().effects_device_lost();
        }
        let fx = fixture.state_mut().fx_mut();
        if n == 5 {
            fx.drag_to(id, rect(70.0, 100.0), Scale120::ONE, at);
        }
        if n == 20 {
            fx.release(id, at);
        }
        fx.begin_frame(output, at);
        let mesh = fixture.state().fx().mesh_at(id, at);
        assert!(n > 20 || mesh.is_some(), "frame {n}: held, it wobbles");
        frames.push(mesh.map(|mesh| {
            mesh.points()
                .iter()
                .flat_map(|p| [p.x().to_bits(), p.y().to_bits()])
                .collect()
        }));
    }
    frames
}

/// m7-plan 4.10 (F's losses; ADR-021): a device loss in the middle of a drag that wobbles on
/// the default package's declared Wobbly does not touch the simulation: it goes on through the
/// loss, held then let go, its control points at every frame bit for bit those of the same
/// drag without the loss.
#[test]
fn a_declared_wobble_goes_on_through_a_loss_bit_for_bit() {
    let without = wobble_bits(None);
    assert_eq!(wobble_bits(None), without, "the run is the same twice");
    for lost_at in [3, 12, 25] {
        assert_eq!(
            wobble_bits(Some(lost_at)),
            without,
            "the loss before frame {lost_at}"
        );
    }
    assert_ne!(without[0], without[59], "it moved");
}
