// SPDX-License-Identifier: GPL-3.0-or-later
//! L0/L1 of the declared effects through the app (m7-plan 4.4, 7): the SDK's samples (the
//! wire fixture `effects-sdk`: zoom, fade, zap, squeezimize; and the grid's untaken ones) taken
//! as the app takes a declaration and run by fx give koke-ir's values on the E0/E1 grid, bit
//! for bit, and fx's built-in look where the sample mirrors one; config.toml's symbols; the
//! CPU watch's status as `kokectl effects status` tells it.

use std::path::Path;
use std::time::Duration;

use koke_geom::{GlobalLogical, Rect};
use koke_ir::Solver;
use koke_policy::config_symbols::{ConfigKind, SYMBOLS};
use koke_policy::contract::ui::UiAnimation;
use koke_policy::contract::{
    AnimationSpec, Command, DeclareEffect, Effect, EffectBody, EffectCase, EffectChannel, EffectId,
    EffectInput, EffectKind, EffectLook, EffectMotion, EffectOutput, EffectPrecision, EffectSymbol,
    EffectValue, FromPolicy, IrProgram, IrSymbol,
};
use koke_policy::wire::Decoder;
use koke_time::MonoTime;

use super::{compile, config_table, kind_of};
use crate::config::Config;
use crate::fx::cpu_watch::{Declaration, Stop, StopReason, WatchKind, WindowStatus};
use crate::fx::declared::{ConfigTable, Evaluated, Kind, Run, StartContext, Timing};
use crate::fx::{Trigger, VisualState, look_of_channels};

use crate::fx::declared::effects_grid::{GridCase, Scenario, cases, same};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../proto/kokewm/policy/v1/testdata/tier4/effects-sdk.frames"
);

/// The fixture's declarations, as koke-policy takes them.
fn fixture() -> Vec<DeclareEffect> {
    let mut decoder = Decoder::default();
    decoder.push(&std::fs::read(Path::new(FIXTURE)).expect("the fixture"));
    let Ok(Some(FromPolicy::Commands(commands))) = decoder.next_message::<FromPolicy>() else {
        panic!("the fixture's commands");
    };
    commands
        .into_iter()
        .map(|command| match command {
            Command::DeclareEffect(declare) => {
                koke_policy::effect::check(*declare).expect("a sample of the right shape")
            }
            other => panic!("not a declaration: {other:?}"),
        })
        .collect()
}

fn effect_symbol(name: &str) -> EffectSymbol {
    match name {
        "RestLeft" => EffectSymbol::RestLeft,
        "RestTop" => EffectSymbol::RestTop,
        "RestRight" => EffectSymbol::RestRight,
        "RestBottom" => EffectSymbol::RestBottom,
        "ZoomFrom" => EffectSymbol::ZoomFrom,
        "Showing" => EffectSymbol::Showing,
        other => panic!("a start symbol the grid does not use: {other}"),
    }
}

fn output_of(name: &str) -> EffectOutput {
    match name {
        "DrawnLeft" => EffectOutput::DrawnLeft,
        "DrawnTop" => EffectOutput::DrawnTop,
        "DrawnRight" => EffectOutput::DrawnRight,
        "DrawnBottom" => EffectOutput::DrawnBottom,
        "Alpha" => EffectOutput::Alpha,
        "Rotation" => EffectOutput::Rotation,
        "Squeeze" => EffectOutput::Squeeze,
        other => panic!("an output the grid does not use: {other}"),
    }
}

/// A grid case's effect as a declaration (the untaken samples are on no wire fixture): its
/// programs and values as the grid has them, each value timed over 300 ms.
fn grid_body(case: &GridCase) -> EffectBody {
    let inputs = |names: &[String]| -> Vec<IrSymbol> {
        names
            .iter()
            .map(|name| match name.split_once(':').expect("a kind") {
                ("start", symbol) => IrSymbol::Start(effect_symbol(symbol)),
                ("driven", i) => IrSymbol::Driven(i.parse().unwrap()),
                ("start-output", i) => IrSymbol::StartOutput(i.parse().unwrap()),
                (kind, _) => panic!("{kind}"),
            })
            .collect()
    };
    let look = |name: &str| match name {
        "Scale" => EffectLook::Scale,
        "Alpha" => EffectLook::Alpha,
        "Squeeze" => EffectLook::Squeeze,
        "Zap" => EffectLook::Zap,
        other => panic!("{other}"),
    };
    EffectBody {
        kinds: vec![EffectKind::Open],
        atoms: Vec::new(),
        cases: vec![EffectCase {
            mask: 0,
            start: IrProgram {
                code: case.start.clone(),
                inputs: inputs(&case.start_inputs),
            },
            values: case
                .values
                .iter()
                .map(|(channel, from, to)| EffectValue {
                    channel: EffectChannel::Look(look(channel)),
                    from: *from as u32,
                    to: *to as u32,
                    velocity: None,
                    motion: EffectMotion::Animation(UiAnimation::Timed(AnimationSpec {
                        effect: Effect::Fade,
                        duration_ms: 300,
                        curve: None,
                        params: None,
                        user_effect: None,
                    })),
                    precision: EffectPrecision::Fraction,
                })
                .collect(),
            frame: IrProgram {
                code: case.frame.clone(),
                inputs: inputs(&case.frame_inputs),
            },
            outputs: case.outputs.iter().map(|o| output_of(o)).collect(),
        }],
        input: EffectInput::Window,
        reach: 0.0,
        fallback: None,
        shader: None,
        bindings: Vec::new(),
    }
}

fn rect(scenario: &Scenario, edges: [&str; 4], or: [f64; 4]) -> Rect<f64, GlobalLogical> {
    let [l, t, r, b] =
        [0, 1, 2, 3].map(|i| scenario.symbols.get(edges[i]).copied().unwrap_or(or[i]));
    Rect::from_edges(l, t, r, b).expect("a rectangle")
}

/// The look fx draws of frame outputs `got` (named `outputs`), as m7-plan 4.4 says: the
/// edges, alpha clamped, a rotation, a squeeze into `into` unless 0; broken when one is not
/// finite or the edges are crossed.
fn drawn(
    outputs: &[String],
    got: &[f64],
    rest: Rect<f64, GlobalLogical>,
    into: Rect<f64, GlobalLogical>,
) -> Evaluated {
    if got.iter().any(|v| !v.is_finite()) {
        return Evaluated::Broken;
    }
    let mut visual = VisualState::identity(rest);
    let mut edges = [rest.left(), rest.top(), rest.right(), rest.bottom()];
    for (name, value) in outputs.iter().zip(got) {
        match name.as_str() {
            "DrawnLeft" => edges[0] = *value,
            "DrawnTop" => edges[1] = *value,
            "DrawnRight" => edges[2] = *value,
            "DrawnBottom" => edges[3] = *value,
            "Alpha" => visual.alpha = value.clamp(0.0, 1.0),
            "Rotation" => visual.rotation = *value,
            "Squeeze" if *value != 0.0 => {
                visual.squeeze = Some(crate::fx::Squeeze {
                    into,
                    t: value.clamp(0.0, 1.0),
                })
            }
            "Squeeze" => {}
            other => panic!("{other}"),
        }
    }
    match Rect::from_edges(edges[0], edges[1], edges[2], edges[3]) {
        Ok(r) => visual.drawn = r,
        Err(_) => return Evaluated::Broken,
    }
    Evaluated::Look(visual)
}

/// How far past the rest the grid's looks are compared (the most an effect may reach).
const REACH: f64 = 512.0;

/// Whether `look` draws within [`REACH`] of `rest`.
fn within_reach(look: &Evaluated, rest: Rect<f64, GlobalLogical>) -> bool {
    let Evaluated::Look(visual) = look else {
        return true;
    };
    let d = visual.drawn;
    d.left() >= rest.left() - REACH
        && d.top() >= rest.top() - REACH
        && d.right() <= rest.right() + REACH
        && d.bottom() <= rest.bottom() + REACH
}

#[test]
fn the_sdks_samples_through_the_app_give_koke_irs_values_and_the_built_in_look() {
    let declared = fixture();
    let by_name = |name: &str| -> Option<&DeclareEffect> {
        let id = match name {
            "zoom" => 1,
            "fade" => 2,
            "zap" => 3,
            "squeezimize" => 4,
            _ => return None,
        };
        declared.iter().find(|d| d.id == EffectId(id))
    };
    let t = MonoTime::from_since_origin(Duration::from_secs(5));
    let mut compared = (0usize, 0usize);
    for case in cases() {
        let mirrors = by_name(&case.effect).is_some();
        let mut body = match by_name(&case.effect) {
            Some(declare) => declare.body.clone().expect("a body"),
            None => grid_body(&case),
        };
        // The grid drives values past their ends (a scale of 1.5): reach far enough that the
        // clamp to the hull (the fx tests') leaves them as the programs give them.
        body.reach = REACH as f32;
        let effect = std::rc::Rc::new(
            compile(EffectId(9), 1, &body).unwrap_or_else(|e| panic!("{}: {e}", case.name())),
        );
        let solved = case.check();
        for scenario in &case.scenarios {
            let rest = rect(
                scenario,
                ["RestLeft", "RestTop", "RestRight", "RestBottom"],
                [0.0, 0.0, 0.0, 100.0],
            );
            let mut context = StartContext::new(Kind::Open, true, rest, rest);
            if let Some(showing) = scenario.symbols.get("Showing") {
                context.showing = *showing != 0.0;
            }
            context.timing = scenario.symbols.get("ZoomFrom").map(|zoom| Timing {
                duration: Duration::from_millis(300),
                curve: koke_anim::Curve::Linear,
                zoom_from: Some(*zoom),
                slide_gap: None,
            });
            // The squeeze's case with a target squeezes into the rest (fx's join does so).
            if case.mask == 1 {
                context.target_hint = Some(rest);
            }
            let run = Run::start(
                effect.clone(),
                &context,
                &ConfigTable::default(),
                |_, _| None,
                None,
                t,
                &mut Solver::default(),
            )
            .unwrap_or_else(|e| panic!("{}: {e}", case.name()));
            assert_eq!(
                run.case(),
                effect.table.case(case.mask).unwrap(),
                "{}",
                case.name()
            );
            let started = solved.start(&case, scenario);
            for (i, (_, from, to)) in case.values.iter().enumerate() {
                assert!(
                    same(run.start_outputs()[*from], scenario.ends[2 * i]),
                    "{} from",
                    case.name()
                );
                assert!(
                    same(run.start_outputs()[*to], scenario.ends[2 * i + 1]),
                    "{} to",
                    case.name()
                );
            }
            for (driven, reference) in &scenario.points {
                let got = run.evaluate_with(rest, driven, t, &mut Solver::default());
                let solver = solved.frame(&case, &started, driven);
                for (a, b) in solver.iter().zip(reference) {
                    assert!(same(*a, *b), "{}: koke-ir against the grid", case.name());
                }
                let want = drawn(&case.outputs, &solver, rest, rest);
                if !within_reach(&want, rest) {
                    continue;
                }
                assert_eq!(got, want, "{} driven {driven:?}", case.name());
                compared.0 += 1;
                if mirrors {
                    let channel = |name: &str, or: f64| {
                        case.values
                            .iter()
                            .position(|(c, _, _)| c == name)
                            .map_or(or, |i| driven[i])
                    };
                    let mut look = look_of_channels(
                        channel("Scale", 1.0),
                        channel("Alpha", 1.0),
                        channel("Squeeze", 0.0),
                        channel("Zap", 0.0),
                        rest,
                        Some(rest),
                    );
                    // The look squeezes nothing at 0 (a negative squeeze clamped), where the
                    // program says 0 (fx's join, `fx::look::ir_join`).
                    look.squeeze = look.squeeze.filter(|squeeze| squeeze.t != 0.0);
                    assert_eq!(
                        got,
                        Evaluated::Look(look),
                        "{} driven {driven:?}",
                        case.name()
                    );
                    compared.1 += 1;
                }
            }
        }
    }
    assert!(
        compared.0 >= 1380 && compared.1 >= 1284,
        "every point of the grid: {compared:?}"
    );
}

#[test]
fn every_sample_of_the_fixture_compiles_with_its_kinds() {
    let kinds: Vec<Vec<Kind>> = fixture()
        .iter()
        .map(|d| {
            compile(d.id, 1, d.body.as_ref().unwrap())
                .unwrap()
                .kinds
                .clone()
        })
        .collect();
    assert_eq!(
        kinds,
        [
            vec![Kind::Open],
            vec![Kind::Open, Kind::Close],
            vec![Kind::Close],
            vec![Kind::Minimize]
        ]
    );
}

/// The seam of E4's two halves: the C# default package as a stage-4 connection sends it (the
/// wire fixture `effects-default`) holds the copy's default-tier condition with config.toml's
/// defaults, so a copy written from it keeps a default tier.
#[test]
fn the_default_package_holds_the_default_tiers_condition() {
    use crate::app::declared_copy::tier::DefaultCondition as _;

    let mut decoder = Decoder::default();
    decoder.push(
        &std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../proto/kokewm/policy/v1/testdata/tier4/effects-default.frames"
        ))
        .expect("the fixture"),
    );
    let Ok(Some(FromPolicy::Commands(commands))) = decoder.next_message::<FromPolicy>() else {
        panic!("the fixture's commands");
    };
    let condition = super::FxSettles::new(config_table(&Config::default()));
    let mut stands_for = Vec::new();
    for command in commands {
        if let Command::DeclareEffect(declare) = command {
            let declare = koke_policy::effect::check(*declare).expect("a declaration");
            assert_eq!(
                condition.effect(&declare),
                Ok(()),
                "{:?}",
                declare.stands_for
            );
            stands_for.push(declare.stands_for);
        }
    }
    assert_eq!(stands_for.len(), 6);
}

#[test]
fn a_program_koke_ir_refuses_is_a_compile_error() {
    let mut declare = fixture().remove(0);
    let body = declare.body.as_mut().unwrap();
    body.cases[0].frame.code.truncate(10);
    assert!(compile(declare.id, 1, body).is_err());
}

/// CX5-2: the product's check of a declaration's programs is fx's compile (koke-ir): a body
/// fx runs passes, one koke-ir refuses is refused with why.
#[test]
fn fx_s_check_of_the_programs_is_koke_ir_s() {
    use crate::app::policy::declarations::effects::ProgramCheck as _;
    let good = fixture().remove(0);
    assert_eq!(super::FxCompiles.check(&good), Ok(()));
    let mut broken = good;
    broken.body.as_mut().unwrap().cases[0]
        .frame
        .code
        .truncate(10);
    assert!(super::FxCompiles.check(&broken).is_err());
}

/// CX5-1: kokeWM's revisions keep each id's count and a digest of its last body, and past
/// [`REVISIONS_CAP`] ids forget those seen longest ago that nothing keeps (the set fx runs,
/// the copy's default tier, the CPU watch's: J-6179); a body seen again is the same revision,
/// another a new one.
#[test]
fn the_revisions_past_their_cap_forget_the_ids_seen_longest_ago_nothing_keeps() {
    use super::{REVISIONS_CAP, Revisions};
    let body = fixture().remove(0).body.unwrap();
    let mut other = body.clone();
    other.reach += 1.0;
    let mut revisions = Revisions::default();
    let over = REVISIONS_CAP as u32 + 10;
    for id in 0..over {
        revisions.begin();
        assert_eq!(revisions.of(EffectId(id), &body), (1, false));
    }
    revisions.begin();
    assert_eq!(
        revisions.of(EffectId(0), &body),
        (1, false),
        "the same body"
    );
    assert_eq!(
        revisions.of(EffectId(1), &other),
        (2, false),
        "another body"
    );
    revisions.prune(|id| id == 2 || id == 3);
    assert_eq!(revisions.len(), REVISIONS_CAP);
    for kept in [0, 1, 2, 3] {
        assert!(revisions.contains(kept), "{kept}");
    }
    for forgotten in 4..14 {
        assert!(!revisions.contains(forgotten), "{forgotten}");
    }
    assert!(revisions.contains(14));
    revisions.prune(|_| false);
    assert_eq!(
        revisions.len(),
        REVISIONS_CAP,
        "within the cap: nothing more"
    );
}

#[test]
fn the_config_table_has_every_number_bool_and_animation_symbol() {
    let table = config_table(&Config::default());
    for symbol in SYMBOLS {
        match symbol.kind {
            ConfigKind::Number | ConfigKind::Bool => {
                assert!(table.number(symbol.path).is_finite(), "{}", symbol.path)
            }
            ConfigKind::Animation => {
                let _ = table.animation(symbol.path);
            }
            ConfigKind::Colour => {}
        }
    }
    assert_eq!(table.number("animations.open.duration_ms"), 400.0);
    assert_eq!(
        table.animation("animations.open"),
        koke_ui::Animation::Timed {
            duration_ms: 400,
            curve: Some(koke_anim::Curve::wf_circle())
        }
    );
    assert_eq!(table.number("effects.wobbly.enabled"), 1.0);
}

#[test]
fn a_change_runs_the_kind_of_its_trigger_and_direction() {
    assert_eq!(kind_of(Trigger::Open, true), Kind::Open);
    assert_eq!(kind_of(Trigger::Minimize, false), Kind::Minimize);
    assert_eq!(kind_of(Trigger::Minimize, true), Kind::Restore);
    assert_eq!(kind_of(Trigger::State, true), Kind::State);
}

#[test]
fn the_cpu_watch_tells_kokectl_its_stops_and_windows() {
    let declaration = Declaration {
        kind: WatchKind::Effect,
        id: 7,
        revision: 3,
    };
    let stop = |declaration| Stop {
        declaration,
        reason: StopReason::Window,
        median: Duration::from_micros(61),
        longest: Duration::from_micros(90),
    };
    let user = Declaration {
        id: 8,
        ..declaration
    };
    // AU-2: a default package's effect with the built-in it stands for.
    let stops = super::stopped_reply(&[stop(declaration), stop(user)], |d| {
        (d == declaration).then_some(crate::fx::EffectKind::Slide)
    });
    let reply = |id, stands_for: Option<&str>| koke_ipc::reply::StoppedDeclaration {
        kind: "effect".into(),
        id,
        revision: 3,
        reason: "cpu".into(),
        median_ns: 61_000,
        longest_ns: 90_000,
        stands_for: stands_for.map(Into::into),
    };
    assert_eq!(stops, [reply(7, Some("slide")), reply(8, None)]);
    let windows = super::cpu_windows_reply(&[WindowStatus {
        declaration,
        frames: 30,
        over: 12,
    }]);
    assert_eq!(
        windows,
        [koke_ipc::reply::BudgetWindow {
            pass: "cpu".into(),
            output: String::new(),
            declaration: "effect 7 r3".into(),
            budget_ns: 50_000,
            submissions: 30,
            over: 12,
        }]
    );
}

mod through_the_app {
    //! L2: a transition the policy names a declared effect with (`user_effect`) runs it on a
    //! window of the headless fixture, from the set E5's apply hands the app.

    use std::time::Duration;

    use koke_policy::contract::DeclareEffect;
    use koke_time::{Clock as _, MonoTime};

    use crate::app::clock::MonotonicClock;
    use crate::app::declared_copy::source::BuiltIns;
    use crate::app::policy::bridge::Effect;
    use crate::app::presentation::{FrameId, Redraw};
    use crate::app::transitions::{TransitionChoice as AppChoice, TransitionTarget};
    use crate::elements::scene::SceneSnapshot;
    use crate::fx::{EffectKind, TransitionDefaults, TransitionSpec, Trigger};
    use crate::input::OutputId;
    use crate::testkit::client::ShmContents;
    use crate::testkit::fixture::Fixture;
    use crate::wm::WindowId;
    use crate::wm::ops::WmOp;

    const REFRESH: Duration = Duration::from_millis(16);

    fn after(t: MonoTime, d: Duration) -> MonoTime {
        t.checked_add(d).expect("a time")
    }

    /// Opens and minimizes fade over `ms` as configured.
    fn fading(ms: u64) -> TransitionDefaults {
        let spec = TransitionSpec {
            effect: EffectKind::Fade,
            duration: Duration::from_millis(ms),
            curve: koke_anim::Curve::wf_linear(),
            params: None,
        };
        let mut defaults = TransitionDefaults::AT_ONCE;
        defaults.set(Trigger::Open, Some(spec.clone()));
        defaults.set(Trigger::Minimize, Some(spec));
        defaults
    }

    fn draw(fixture: &mut Fixture, id: OutputId, target: MonoTime) -> (SceneSnapshot, bool) {
        let scene = fixture.state_mut().scene_at(id, target);
        fixture.state_mut().take_redraw();
        let frame = FrameId(target.since_origin().as_nanos() as u64);
        fixture
            .state_mut()
            .output_redrawn(id, Redraw::Submitted(frame));
        let asks = fixture.state_mut().take_redraw().animating.contains(&id);
        (scene, asks)
    }

    /// The fixture with the SDK's samples declared (ids 1 to 4) and one window opening as
    /// `choice` says.
    fn opened(choice: AppChoice) -> (Fixture, OutputId, WindowId) {
        opened_with(choice, BuiltIns::StandIn)
    }

    /// [`opened`] with kokeWM's built-in effects `built_ins`.
    fn opened_with(choice: AppChoice, built_ins: BuiltIns) -> (Fixture, OutputId, WindowId) {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().set_transition_defaults(fading(400));
        fixture.state_mut().set_built_ins(built_ins);
        let declared = super::fixture();
        hand_over(&mut fixture, &declared);
        let output = fixture.output_id();
        let mut client = fixture.connect().expect("a client");
        let toplevel = client.create_toplevel().expect("a toplevel");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let id = fixture
            .state()
            .windows()
            .iter()
            .map(|(id, _)| id)
            .next()
            .expect("a window");
        fixture
            .state_mut()
            .apply_effect(Effect::Transition(TransitionTarget::Open(id), choice));
        client
            .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
            .expect("mapped");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        (fixture, output, id)
    }

    /// The set E5's query gives (each effect's ID and body), handed to the app.
    fn hand_over(fixture: &mut Fixture, declared: &[DeclareEffect]) {
        fixture.state_mut().declared_effects_changed(declared);
    }

    /// m7-plan 4.11 and J-5633 (E2-watch): the wire carries no revision, so kokeWM counts
    /// them from the set it is handed. The same body is the same revision (a stopped one
    /// stays stopped); another body of the ID is a new one, after a forget too.
    #[test]
    fn kokewm_counts_the_revisions_of_the_set_it_is_handed() {
        let mut fixture = Fixture::new().expect("a fixture");
        let declared = super::fixture();
        let zoom = declared[0].id.0;
        let revision = |fixture: &mut Fixture| fixture.state_mut().fx_mut().declared_revision(zoom);
        hand_over(&mut fixture, &declared);
        let first = revision(&mut fixture).expect("declared");
        hand_over(&mut fixture, &declared);
        assert_eq!(revision(&mut fixture), Some(first), "the same body");
        let mut changed = declared.clone();
        changed[0].body.as_mut().expect("a body").reach += 1.0;
        hand_over(&mut fixture, &changed);
        let second = revision(&mut fixture).expect("declared");
        assert!(second > first, "{second} after {first}");
        hand_over(&mut fixture, &changed[1..]);
        assert_eq!(revision(&mut fixture), None, "forgotten");
        hand_over(&mut fixture, &declared);
        let third = revision(&mut fixture).expect("declared");
        assert!(third > second, "{third} after {second}");
    }

    /// CX5-1: a host that keeps resetting and declaring new ids does not grow kokeWM's
    /// revisions without bound: past their cap they forget the ids nothing keeps.
    #[test]
    fn a_host_that_keeps_declaring_new_ids_keeps_kokewm_s_revisions_bounded() {
        use super::super::REVISIONS_CAP;
        let mut fixture = Fixture::new().expect("a fixture");
        let zoom = super::fixture().remove(0);
        for round in 0..48u32 {
            let set: Vec<DeclareEffect> = (0..64)
                .map(|k| DeclareEffect {
                    id: koke_policy::contract::EffectId(1 + round * 64 + k),
                    ..zoom.clone()
                })
                .collect();
            hand_over(&mut fixture, &set);
            let held = fixture.state().declared_revisions.len();
            assert!(held <= REVISIONS_CAP, "round {round}: {held}");
        }
        assert_eq!(fixture.state_mut().fx_mut().declared_ids().len(), 64);
    }

    /// CX5-5 (J-6281): the same body declared again with its mark changed (the default
    /// package's slide, then the policy's own, then the default package's again) is the same
    /// revision, and fx's effect stands for what the set says each time.
    #[test]
    fn a_mark_changed_on_the_same_body_reaches_fx_in_the_same_revision() {
        use koke_policy::contract::Effect;

        use crate::fx::EffectKind;
        let mut fixture = Fixture::new().expect("a fixture");
        let marked = super::super::default_package::declarations()
            .into_iter()
            .find(|d| d.stands_for == Some(Effect::Slide))
            .expect("the default slide");
        let own = DeclareEffect {
            default_package: false,
            stands_for: None,
            ..marked.clone()
        };
        let id = marked.id.0;
        let fx_of = |fixture: &mut Fixture| {
            let fx = fixture.state_mut().fx_mut();
            (fx.declared_revision(id), fx.declared_stands_for(id))
        };
        hand_over(&mut fixture, std::slice::from_ref(&marked));
        let (revision, stands_for) = fx_of(&mut fixture);
        assert!(revision.is_some());
        assert_eq!(stands_for, Some(EffectKind::Slide));
        hand_over(&mut fixture, std::slice::from_ref(&own));
        assert_eq!(fx_of(&mut fixture), (revision, None), "the policy's own");
        hand_over(&mut fixture, std::slice::from_ref(&marked));
        assert_eq!(
            fx_of(&mut fixture),
            (revision, Some(EffectKind::Slide)),
            "the default package's again"
        );
    }

    #[test]
    fn an_open_that_names_the_declared_zoom_zooms_and_ends_at_the_identity() {
        let named = AppChoice::UserEffect {
            effect: 1,
            otherwise: Box::new(AppChoice::Configured),
            timing: None,
        };
        let (mut fixture, output, _) = opened(named);
        let start = MonotonicClock.now();
        let (scene, asks) = draw(&mut fixture, output, after(start, REFRESH));
        let visual = scene.windows[0].visual.clone().expect("in motion");
        // The configured 400 ms linear drives both channels (FromTrigger): the size from a
        // third, the alpha from 0, together.
        assert!(
            visual.drawn.width() < visual.rest.width() && visual.alpha < 1.0,
            "{visual:?}"
        );
        let scale = visual.drawn.width() / visual.rest.width();
        assert!(
            ((scale - 1.0 / 3.0) / (2.0 / 3.0) - visual.alpha).abs() < 1e-9,
            "{visual:?}"
        );
        assert!(asks);
        let (end, asks) = draw(
            &mut fixture,
            output,
            after(start, Duration::from_millis(600)),
        );
        assert!(
            end.windows[0].visual.is_none() && !asks,
            "{:?}",
            end.windows[0].visual
        );
    }

    /// J-5683 (E4: the emergency path on the product path): with no source of effects (no
    /// copy, no declared set) kokeWM's built-in effects stand in until E4's PARITY retires
    /// them; retired, a transition is at once, and a declared effect named runs none.
    #[test]
    fn with_no_source_of_effects_the_built_ins_stand_in_until_retired() {
        for (built_ins, animates) in [(BuiltIns::StandIn, true), (BuiltIns::Retired, false)] {
            for choice in [
                AppChoice::Configured,
                AppChoice::UserEffect {
                    effect: 1,
                    otherwise: Box::new(AppChoice::Configured),
                    timing: None,
                },
            ] {
                let (mut fixture, output, _) = opened_with(choice.clone(), built_ins);
                assert_eq!(fixture.state().effect_source().name(), "emergency");
                let (scene, asks) =
                    draw(&mut fixture, output, after(MonotonicClock.now(), REFRESH));
                assert_eq!(
                    (scene.windows[0].visual.is_some(), asks),
                    (animates, animates),
                    "{built_ins:?} {choice:?}"
                );
            }
        }
    }

    #[test]
    fn a_transition_naming_an_effect_kokewm_does_not_have_takes_its_own() {
        for named in [9, 3] {
            // 9 is not declared; 3 (zap) is a close's, not an open's: the configured fade.
            let choice = AppChoice::UserEffect {
                effect: named,
                otherwise: Box::new(AppChoice::Configured),
                timing: None,
            };
            let (mut fixture, output, _) = opened(choice);
            let (scene, _) = draw(&mut fixture, output, after(MonotonicClock.now(), REFRESH));
            let visual = scene.windows[0].visual.clone();
            assert!(
                visual
                    .as_ref()
                    .is_some_and(|v| v.drawn == v.rest && v.alpha < 1.0),
                "{named}: {visual:?}"
            );
        }
    }

    /// A11: the default package names no user's shader, so its effects start as before, also
    /// in a session where no user's shader may draw (no trial directory): each of its effects,
    /// on each kind it runs on, starts itself with no shader to tell of (its start context's
    /// `shaders_off` is empty), and an opening, a minimize and a restore run it.
    #[test]
    fn the_default_packages_effects_start_as_before_with_no_shader_to_tell_of() {
        use crate::app::trial::{TrialPlace, Trials};
        use crate::fx::declared::Kind;
        use crate::fx::{DeclaredChoice, Started, TransitionChoice};

        let (mut fixture, _, id) = opened(AppChoice::AtOnce);
        let state = fixture.state_mut();
        state.start_effects(Trials::open(TrialPlace {
            state: None,
            bypass: false,
            build: None,
        }));
        state.hold_the_default_package();
        let now = MonotonicClock.now();
        let mut started = 0;
        for effect in super::super::default_package::fx_effects() {
            assert!(state.fx().start_shaders(effect.id).is_empty());
            for &kind in &effect.kinds {
                let showing = !matches!(kind, Kind::Close | Kind::Minimize);
                let choice = TransitionChoice::Declared(DeclaredChoice {
                    effect: effect.id,
                    otherwise: Box::new(TransitionChoice::AtOnce),
                    timing: None,
                    context: None,
                });
                let choice = state.with_kind_context(id, kind, showing, choice);
                let TransitionChoice::Declared(declared) = &choice else {
                    panic!("{kind:?} of {}: {choice:?}", effect.id);
                };
                assert_eq!(declared.effect, effect.id);
                let context = declared.context.as_deref().expect("a context");
                assert!(context.shaders_off.is_empty(), "{kind:?} of {}", effect.id);
                if matches!(kind, Kind::Open | Kind::Minimize | Kind::Restore) {
                    if showing {
                        state.fx_mut().show(id, &choice, now);
                    } else {
                        state.fx_mut().hide(id, &choice, now);
                    }
                    assert!(
                        matches!(
                            state.fx().started(id),
                            Started::Declared { effect, .. } if effect == declared.effect
                        ),
                        "{kind:?} of {}",
                        effect.id
                    );
                    started += 1;
                }
            }
        }
        assert!(
            started >= 3,
            "an opening, a minimize and a restore: {started}"
        );
    }

    #[test]
    fn a_minimize_that_names_the_declared_squeezimize_fades_without_a_target_and_hides() {
        let (mut fixture, output, id) = opened(AppChoice::AtOnce);
        fixture.state_mut().apply_effect(Effect::Transition(
            TransitionTarget::Minimize(id),
            AppChoice::UserEffect {
                effect: 4,
                otherwise: Box::new(AppChoice::AtOnce),
                timing: None,
            },
        ));
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::SetMinimized(id, true)));
        let start = MonotonicClock.now();
        let mut alphas = Vec::new();
        for k in 1..=40 {
            let (scene, asks) = draw(&mut fixture, output, after(start, REFRESH * k));
            alphas.push(
                scene
                    .windows
                    .first()
                    .and_then(|w| w.visual.as_ref().map(|v| v.alpha)),
            );
            if !asks {
                break;
            }
        }
        assert!(matches!(alphas[0], Some(a) if a < 1.0), "{alphas:?}");
        assert_eq!(alphas.last(), Some(&None), "hidden at the end: {alphas:?}");
        assert!(alphas.len() <= 30, "{alphas:?}");
    }
}

/// m7-plan 4.4 (E2-sem): a sample that mirrors a built-in effect, run by fx over time from
/// the trigger's resolved duration and curve, draws what the built-in draws on every frame,
/// bit for bit, for every duration the built-in takes (config.toml's go to 10 s).
#[test]
fn a_mirroring_sample_draws_the_built_in_effect_frame_by_frame() {
    use crate::fx::{
        DeclaredChoice, EffectKind, EffectParams, Fx, TransitionChoice, TransitionSpec,
    };
    use crate::input::OutputId;
    use crate::wm::WindowId;

    const OUT: OutputId = OutputId(1);
    let declared = fixture();
    let rest = Rect::from_edges(100.0, 50.0, 500.0, 350.0).unwrap();
    let output = Rect::from_edges(0.0, 0.0, 1920.0, 1080.0).unwrap();
    let target = Rect::from_edges(900.0, 1040.0, 960.0, 1080.0).unwrap();
    let id = WindowId::from_parts(1, 0);
    let at =
        |ms: u64| MonoTime::from_since_origin(Duration::from_secs(100) + Duration::from_millis(ms));
    for (effect_id, kind, effect, showing) in [
        (1, Kind::Open, EffectKind::Zoom, true),
        (2, Kind::Open, EffectKind::Fade, true),
        (4, Kind::Minimize, EffectKind::Squeezimize, false),
    ] {
        for ms in [300u64, 7000] {
            let squeezes = effect == EffectKind::Squeezimize;
            let spec = TransitionSpec {
                effect,
                duration: Duration::from_millis(ms),
                curve: koke_anim::Curve::wf_circle(),
                params: squeezes.then_some(EffectParams::Squeezimize {
                    target: Some(target),
                }),
            };
            let body = declared
                .iter()
                .find(|d| d.id == EffectId(effect_id))
                .and_then(|d| d.body.clone())
                .expect("the sample");
            let mut by_declaration: Fx = Fx::new();
            by_declaration.declare_effect(compile(EffectId(effect_id), 1, &body).unwrap());
            let mut built_in: Fx = Fx::new();
            for fx in [&mut by_declaration, &mut built_in] {
                fx.begin_frame(OUT, at(0));
            }
            let mut context = StartContext::new(kind, showing, rest, output);
            if squeezes {
                context.target_hint = Some(target);
            }
            let chosen = TransitionChoice::Declared(DeclaredChoice {
                effect: effect_id,
                otherwise: Box::new(TransitionChoice::AtOnce),
                timing: Some(spec.clone()),
                context: Some(Box::new(context)),
            });
            let plain = TransitionChoice::Animate(spec);
            let start = at(1000);
            if showing {
                by_declaration.show(id, &chosen, start);
                built_in.show(id, &plain, start);
            } else {
                by_declaration.hide(id, &chosen, start);
                built_in.hide(id, &plain, start);
            }
            let mut t = start;
            while t <= at(1000 + ms + 48) {
                by_declaration.begin_frame(OUT, t);
                built_in.begin_frame(OUT, t);
                let name = format!("sample {effect_id} over {ms} ms at {t:?}");
                assert_eq!(
                    by_declaration.vanishing(id, t),
                    built_in.vanishing(id, t),
                    "{name}"
                );
                if showing || built_in.vanishing(id, t) {
                    assert_eq!(
                        by_declaration.sample(OUT, id, rest, t),
                        built_in.sample(OUT, id, rest, t),
                        "{name}"
                    );
                    assert_eq!(
                        by_declaration.needs_frame(OUT),
                        built_in.needs_frame(OUT),
                        "{name}"
                    );
                }
                t = t.checked_add(Duration::from_millis(16)).unwrap();
            }
        }
    }
}

/// J-6172 (m7-plan 4.4's order: the rule's duration and curve, then config.toml's, then the
/// declaration's): a rule whose `effect` leaves the rest to kokeWM (`Unspecified`) and names a
/// declared effect gives that effect its own duration and curve; config.toml's params stay.
/// A rule of a built-in effect gives its spec as before, and one of no duration says nothing.
#[test]
fn a_rule_of_no_built_in_effect_gives_the_declared_effect_its_duration_and_curve() {
    use koke_policy::contract::{CubicBezier, Curve as RuleCurve};
    use koke_policy::transition::Chosen;

    use crate::app::policy::bridge::transition_choice;
    use crate::fx::{EffectKind, EffectParams, TransitionChoice, TransitionSpec};

    let configured = TransitionSpec {
        effect: EffectKind::Zoom,
        duration: Duration::from_millis(300),
        curve: koke_anim::Curve::Linear,
        params: Some(EffectParams::Zoom { from_scale: 0.5 }),
    };
    let timing = |effect: Effect, duration_ms: u32| {
        let spec = AnimationSpec {
            effect,
            duration_ms,
            curve: Some(RuleCurve::Bezier(CubicBezier {
                x1: 0.0,
                y1: 0.544,
                x2: 0.44,
                y2: 1.0,
            })),
            params: None,
            user_effect: Some(EffectId(1)),
        };
        let said = transition_choice(Chosen::Declared(spec)).said();
        match TransitionChoice::choose([said], Some(&configured)) {
            TransitionChoice::Declared(declared) => declared.timing.expect("a timing"),
            other => panic!("not declared: {other:?}"),
        }
    };
    let unspecified = timing(Effect::Unspecified, 700);
    assert_eq!(unspecified.duration, Duration::from_millis(700));
    assert_eq!(unspecified.curve, koke_anim::Curve::wf_circle());
    assert_eq!(
        unspecified.params, configured.params,
        "config.toml's params"
    );
    let fade = timing(Effect::Fade, 250);
    assert_eq!(
        (fade.effect, fade.duration, fade.curve),
        (
            EffectKind::Fade,
            Duration::from_millis(250),
            koke_anim::Curve::wf_circle()
        )
    );
    assert_eq!(
        timing(Effect::Unspecified, 0),
        configured,
        "no duration of its own"
    );
}
