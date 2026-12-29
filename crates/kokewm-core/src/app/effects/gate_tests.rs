// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the heavy effects that go through the gate as zap and crossfade do (ADR-027 decisions
//! 12 and 13; J-1100, J-1214): squeezimize, wobbly, expo and the switcher start only through
//! their trials (else their defaults: at once, moving without wobbling, no mode); the
//! submissions of the frames that drew them use them and prove their trials; their passes
//! (a bent window's layer, an overview's layers and mips) are watched by the budget, which
//! sends them back; and the switcher, while it may not run, gives Alt+Tab back to the
//! policy's cycle.

use std::time::Duration;

use koke_geom::{Point, Rect, Scale120, Size};
use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId as PolicyGroupId, PolicyOutputId,
};
use koke_render::{FrameTimes, PassTimes};
use koke_resource::retire::GpuPoint;
use koke_time::{Clock as _, MonoTime};
use tempfile::TempDir;

use super::{Effect, PassKind};
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::frame_times::SettledWork;
use crate::app::overview::Mode;
use crate::app::policy::bridge::{Effect as Apply, policy_window};
use crate::app::presentation::{FrameId, Redraw};
use crate::app::trial::{BuildId, PROVEN_AFTER, TrialPlace, TrialState, Trials};
use crate::fx::TransitionDefaults;
use crate::input::OutputId;
use crate::testkit::client::{ClientToplevel, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_E, KEY_LEFTALT, KEY_LEFTMETA, KEY_TAB};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

fn later(ms: u64) -> MonoTime {
    MonotonicClock
        .now()
        .checked_add(Duration::from_millis(ms))
        .expect("a time")
}

/// The fixture's heavy effects kept with trial markers in a directory of their own, which the
/// caller keeps.
fn with_markers(fixture: &mut Fixture) -> TempDir {
    let dir = tempfile::tempdir().expect("a directory");
    fixture.state_mut().start_effects(Trials::open(TrialPlace {
        state: Some(dir.path()),
        bypass: false,
        build: BuildId::of("a1b2c3d4e5f6-000000000000-111111111111", || {
            Err(std::io::ErrorKind::NotFound.into())
        }),
    }));
    dir
}

fn trial(fixture: &Fixture, effect: Effect) -> TrialState {
    fixture
        .state()
        .effects()
        .status()
        .iter()
        .find(|s| s.effect == effect)
        .map(|s| s.trial)
        .expect("the effect's status")
}

/// `output`'s latest scene is submitted as `n`, settles measured with `times` (as the
/// backends hand it over), and completes; the trials it used are proven once
/// [`PROVEN_AFTER`] passed.
fn submit_and_prove(fixture: &mut Fixture, output: OutputId, n: u64) {
    let point = GpuPoint::new(n);
    let state = fixture.state_mut();
    state.effects_submitted(output, point, &[]);
    state.effects_frames_settled(
        output,
        &[SettledWork {
            point,
            t_render: later(0),
            times: FrameTimes::Measured(PassTimes::default()),
        }],
    );
    let proven_at = later(0)
        .checked_add(PROVEN_AFTER)
        .and_then(|t| t.checked_add(Duration::from_secs(2)))
        .expect("a time");
    state.effects_completed(point, proven_at);
}

/// 24 submissions of `output` whose scenes ran `kind` for `effect`, each overrunning twice
/// the kind's budget (5 ms), settle: the budget sends `effect` back.
fn overrun(fixture: &mut Fixture, output: OutputId, kind: PassKind, effect: Effect) {
    let over = Some(Duration::from_millis(5));
    let times = match kind {
        PassKind::Snapshot => PassTimes {
            snapshot: over,
            ..PassTimes::default()
        },
        PassKind::Layer => PassTimes {
            layer: over,
            ..PassTimes::default()
        },
        PassKind::MipGen => PassTimes {
            mip_gen: over,
            ..PassTimes::default()
        },
        PassKind::Post => PassTimes {
            post: over,
            ..PassTimes::default()
        },
        PassKind::Blur => unreachable!("the blur's overruns send no effect back"),
        PassKind::User => unreachable!("the user draws' overruns send shaders back"),
    };
    let state = fixture.state_mut();
    for n in 1000..1024 {
        state.effect_pass_used(output, kind, effect);
        state.effects_submitted(output, GpuPoint::new(n), &[]);
        state.effects_frames_settled(
            output,
            &[SettledWork {
                point: GpuPoint::new(n),
                t_render: later((n - 1000) * 16),
                times: FrameTimes::Measured(times),
            }],
        );
    }
}

/// One window of `client` at (100, 100), 64x48.
fn one_window(fixture: &mut Fixture, client: &mut TestClient) -> (ClientToplevel, WindowId) {
    let toplevel = fixture.map_toplevel(client).expect("a toplevel");
    let id = fixture.state().windows().focus().expect("the window");
    let rest = Rect::new(
        Point::new(100.0, 100.0),
        Size::new(64.0, 48.0).expect("a size"),
    )
    .expect("a rect");
    fixture
        .state_mut()
        .apply_effect(Apply::Wm(WmOp::Place(id, rest)));
    fixture.roundtrip(client).expect("a roundtrip");
    (toplevel, id)
}

/// Mod (Super) and the left button take hold of the window at (110, 110) and drag it right.
fn drag(fixture: &mut Fixture) {
    fixture.key(KEY_LEFTMETA, true);
    fixture.pointer_at(110.0, 110.0);
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_LEFTMETA, false);
    for i in 1..=4 {
        fixture.pointer_at(110.0 + 40.0 * f64::from(i), 110.0);
    }
}

/// m4-plan E5 (ADR-027 decisions 12, 13): a dragged window wobbles only through the wobbly
/// trial: without the markers it moves without wobbling; with them the grab writes its
/// marker, and the submission of a frame that drew its mesh proves it.
#[test]
fn a_dragged_window_wobbles_only_through_its_trial() {
    for marked in [false, true] {
        let mut fixture = Fixture::new().expect("a fixture");
        let _dir = marked.then(|| with_markers(&mut fixture));
        fixture.state_mut().animate_as_configured();
        fixture.state_mut().hold_the_default_wobbly();
        fixture
            .state_mut()
            .set_transition_defaults(TransitionDefaults::AT_ONCE);
        let mut client = fixture.connect().expect("a client");
        one_window(&mut fixture, &mut client);
        let output = fixture.output_id();
        drag(&mut fixture);
        let scene = fixture.state_mut().scene_at(output, later(16));
        let mesh = scene.windows[0].visual.as_ref().and_then(|v| v.mesh);
        fixture.button(BTN_LEFT, false);
        if !marked {
            assert!(mesh.is_none(), "it moves without wobbling");
            assert_eq!(trial(&fixture, Effect::Wobbly), TrialState::Untried);
            continue;
        }
        assert!(mesh.is_some(), "it wobbles");
        assert_eq!(trial(&fixture, Effect::Wobbly), TrialState::Trying);
        submit_and_prove(&mut fixture, output, 1);
        assert_eq!(trial(&fixture, Effect::Wobbly), TrialState::Proven);
    }
}

/// m4-plan E5: the layer a bent window of several surfaces samples is wobbly's: a Layer pass
/// that overruns its budget in the submissions of such frames sends wobbly back, and the next
/// drag moves the window without wobbling (ADR-027 decision 12's table).
#[test]
fn a_bent_windows_layer_is_wobblys_for_the_budget() {
    use smithay::backend::allocator::Fourcc;
    use smithay::backend::renderer::ImportMem as _;
    use smithay::backend::renderer::element::Id;
    use smithay::utils::Rectangle;

    use crate::elements::scene::SceneWindowLayer;
    use crate::testkit::recording::RecordingRenderer;

    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    fixture.state_mut().animate_as_configured();
    fixture.state_mut().hold_the_default_wobbly();
    fixture
        .state_mut()
        .set_transition_defaults(TransitionDefaults::AT_ONCE);
    let mut client = fixture.connect().expect("a client");
    one_window(&mut fixture, &mut client);
    let output = fixture.output_id();
    drag(&mut fixture);
    let mut renderer = RecordingRenderer::new();
    let texture = renderer
        .import_memory(
            &[255; 4 * 80 * 60],
            Fourcc::Argb8888,
            (80, 60).into(),
            false,
        )
        .expect("a texture");
    let mut scene = fixture.state_mut().scene_at(output, later(16));
    assert!(
        scene.windows[0]
            .visual
            .as_ref()
            .and_then(|v| v.mesh)
            .is_some()
    );
    scene.windows[0].layer = Some(SceneWindowLayer {
        id: Id::new(),
        texture: std::rc::Rc::new(texture),
        rect: Rectangle::new((-4, -4).into(), (80, 60).into()),
        scale: Scale120::ONE,
        revision: 1,
    });
    // The runtime reports the layers it attached, frame after frame.
    let over = FrameTimes::Measured(PassTimes {
        layer: Some(Duration::from_millis(5)),
        ..PassTimes::default()
    });
    for n in 1..=24 {
        fixture.state_mut().scene_layers_attached(output, &scene);
        fixture
            .state_mut()
            .effects_submitted(output, GpuPoint::new(n), &[]);
        fixture.state_mut().effects_frames_settled(
            output,
            &[SettledWork {
                point: GpuPoint::new(n),
                t_render: later(n * 16),
                times: over,
            }],
        );
    }
    assert!(fixture.state().effects().is_withdrawn(Effect::Wobbly));
    fixture.button(BTN_LEFT, false);
    drag(&mut fixture);
    // Past the rest of the wobble let go before (3 s at most).
    let scene = fixture.state_mut().scene_at(output, later(5000));
    assert!(
        scene.windows[0]
            .visual
            .as_ref()
            .and_then(|v| v.mesh)
            .is_none(),
        "it moves without wobbling"
    );
}

/// m4-plan E3 (ADR-027 decisions 12, 13): a minimize squeezes only through the squeezimize
/// trial: without the markers the window goes at once; with them the minimize writes its
/// marker, and the submission of a frame that drew the squeeze proves it.
#[test]
fn a_minimize_squeezes_only_through_its_trial() {
    for marked in [false, true] {
        let mut fixture = Fixture::new().expect("a fixture");
        let _dir = marked.then(|| with_markers(&mut fixture));
        fixture
            .state_mut()
            .set_transition_defaults(TransitionDefaults::wayfire());
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
        let output = fixture.output_id();
        // The opening's zoom ends.
        let opened = later(500);
        fixture.state_mut().scene_at(output, opened);
        fixture.state_mut().output_redrawn(
            output,
            Redraw::Submitted(FrameId(opened.since_origin().as_nanos() as u64)),
        );
        // The clock stands still: the trial's marker may wait for the disk longer than the
        // squeeze takes.
        let _pin = Pin::at(opened);
        client.set_minimized(toplevel).expect("minimized");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        // Halfway, within the simulation's longest step (a longer one jumps to the ends).
        let halfway = opened
            .checked_add(Duration::from_millis(250))
            .expect("a time");
        let scene = fixture.state_mut().scene_at(output, halfway);
        if !marked {
            assert!(
                scene.windows.is_empty(),
                "gone at once: {:?}",
                scene.windows
            );
            assert_eq!(trial(&fixture, Effect::Squeezimize), TrialState::Untried);
            continue;
        }
        let squeeze = scene.windows[0].visual.as_ref().and_then(|v| v.squeeze);
        assert!(squeeze.is_some(), "squeezing");
        assert_eq!(trial(&fixture, Effect::Squeezimize), TrialState::Trying);
        submit_and_prove(&mut fixture, output, 1);
        assert_eq!(trial(&fixture, Effect::Squeezimize), TrialState::Proven);
    }
}

/// Groups 1 and 2 on the grid's first row, the output showing group 1.
fn two_groups(fixture: &mut Fixture) {
    let output = PolicyOutputId(fixture.output_id().0);
    let groups = (0..2)
        .map(|i| GroupDecl {
            id: PolicyGroupId(i + 1),
            name: format!("{}", i + 1),
            output: None,
            cell: Some(GridCell { column: i, row: 0 }),
        })
        .collect();
    fixture.state_mut().apply_commands(
        vec![
            Command::DeclareGroups(groups),
            Command::ActivateGroup {
                output,
                group: PolicyGroupId(1),
                transition: None,
            },
        ],
        2,
    );
}

/// m4-plan E9 (ADR-027 decisions 12, 13): Mod+E opens the expo only through its trial:
/// without the markers nothing opens; with them the opening writes its marker, and the
/// submission of a frame that drew the expo proves it. Its layers' and mips' passes are the
/// expo's for the budget: overrunning, they send it back, and Mod+E opens nothing.
#[test]
fn the_expo_opens_only_through_its_trial_and_its_budget() {
    for marked in [false, true] {
        let mut fixture = Fixture::new().expect("a fixture");
        let _dir = marked.then(|| with_markers(&mut fixture));
        let mut client = fixture.connect().expect("a client");
        let (_, id) = one_window(&mut fixture, &mut client);
        two_groups(&mut fixture);
        fixture.state_mut().apply_commands(
            vec![Command::SetGroup {
                id: policy_window(id),
                group: Some(PolicyGroupId(1)),
            }],
            2,
        );
        let output = fixture.output_id();
        fixture.key_combo(&[KEY_LEFTMETA, KEY_E]);
        if !marked {
            assert_eq!(fixture.state().overview_shown(), None);
            assert_eq!(trial(&fixture, Effect::Expo), TrialState::Untried);
            continue;
        }
        assert_eq!(fixture.state().overview_shown(), Some((Mode::Expo, output)));
        assert_eq!(trial(&fixture, Effect::Expo), TrialState::Trying);
        let scene = fixture.state_mut().scene_at(output, later(400));
        assert!(scene.overview.is_some());
        submit_and_prove(&mut fixture, output, 1);
        assert_eq!(trial(&fixture, Effect::Expo), TrialState::Proven);

        // The frame's preparation drew its thumbnails (the runtime reports it).
        overrun(&mut fixture, output, PassKind::MipGen, Effect::Expo);
        assert!(fixture.state().effects().is_withdrawn(Effect::Expo));
        fixture.key_combo(&[KEY_LEFTMETA, KEY_E]);
        fixture.state_mut().scene_at(output, later(2000));
        assert_eq!(fixture.state().overview_shown(), None);
        fixture.key_combo(&[KEY_LEFTMETA, KEY_E]);
        assert_eq!(fixture.state().overview_shown(), None, "it does not open");
    }
}

/// Alt down, Tab, then where the overview is while Alt is held; Alt up.
fn alt_tab(fixture: &mut Fixture) -> Option<(Mode, OutputId)> {
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_TAB]);
    let shown = fixture.state().overview_shown();
    fixture.key(KEY_LEFTALT, false);
    shown
}

/// m4-plan E13 (ADR-027 decision 12's table): while the switcher may not run, Alt+Tab is the
/// policy's cycle (FloatingPolicy's: it focuses the window behind): without the trial
/// markers, and once the budget sent the switcher back. With them it is the switcher's, and
/// `kokectl effects reset` brings it back.
#[test]
fn alt_tab_is_the_policys_cycle_while_the_switcher_may_not_run() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let output = fixture.output_id();
    let focus = |fixture: &Fixture| fixture.state().window_focus();

    let before = focus(&fixture);
    assert_eq!(
        alt_tab(&mut fixture),
        None,
        "no switcher without the markers"
    );
    assert_ne!(focus(&fixture), before, "the policy's cycle");

    fixture.bypass_trial_markers();
    assert_eq!(alt_tab(&mut fixture), Some((Mode::Switcher, output)));

    overrun(&mut fixture, output, PassKind::MipGen, Effect::Switcher);
    assert!(fixture.state().effects().is_withdrawn(Effect::Switcher));
    let before = focus(&fixture);
    assert_eq!(alt_tab(&mut fixture), None, "sent back by its budget");
    assert_ne!(focus(&fixture), before, "the policy's cycle");

    fixture.state_mut().reset_effects(Some(Effect::Switcher));
    assert_eq!(alt_tab(&mut fixture), Some((Mode::Switcher, output)));
}

/// m4-plan E13 (ADR-027 decisions 12, 13): with the trial markers Alt+Tab opens the switcher
/// and writes its marker; the submission of a frame that drew it proves it.
#[test]
fn the_switchers_frames_prove_its_trial() {
    let mut fixture = Fixture::new().expect("a fixture");
    let _dir = with_markers(&mut fixture);
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let output = fixture.output_id();
    assert_eq!(trial(&fixture, Effect::Switcher), TrialState::Untried);
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_TAB]);
    assert_eq!(
        fixture.state().overview_shown(),
        Some((Mode::Switcher, output))
    );
    assert_eq!(trial(&fixture, Effect::Switcher), TrialState::Trying);
    let scene = fixture.state_mut().scene_at(output, later(100));
    assert!(scene.overview.is_some());
    submit_and_prove(&mut fixture, output, 1);
    fixture.key(KEY_LEFTALT, false);
    assert_eq!(trial(&fixture, Effect::Switcher), TrialState::Proven);
}

/// CP-M4-R1 S2-2: the budget that sends the expo back while it is open ends it at once
/// (`End::EffectWithdrawn`), as a rebuild does: nothing is chosen, the clients have their
/// input back, a frame is asked for, and the next scene draws no overview (its thumbnails
/// are let go of).
#[test]
fn the_expo_sent_back_while_open_ends_at_once_without_a_choice() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    let mut client = fixture.connect().expect("a client");
    let (_, id) = one_window(&mut fixture, &mut client);
    two_groups(&mut fixture);
    fixture.state_mut().apply_commands(
        vec![Command::SetGroup {
            id: policy_window(id),
            group: Some(PolicyGroupId(1)),
        }],
        2,
    );
    let output = fixture.output_id();
    fixture.key_combo(&[KEY_LEFTMETA, KEY_E]);
    assert_eq!(fixture.state().overview_shown(), Some((Mode::Expo, output)));
    assert!(
        fixture
            .state_mut()
            .scene_at(output, later(400))
            .overview
            .is_some()
    );
    let focus = fixture.state().window_focus();
    fixture.state_mut().take_redraw();

    overrun(&mut fixture, output, PassKind::MipGen, Effect::Expo);

    assert!(fixture.state().effects().is_withdrawn(Effect::Expo));
    assert_eq!(
        fixture.state().overview_shown(),
        None,
        "the expo ends at once"
    );
    assert!(
        !fixture.state().overview_owns_keyboard(),
        "the input is the clients'"
    );
    assert_eq!(fixture.state().window_focus(), focus, "nothing was chosen");
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .iteration_damage()
            .is_some(),
        "a frame without the expo is asked for"
    );
    let scene = fixture.state_mut().scene_at(output, later(2000));
    assert!(scene.overview.is_none(), "the next scene draws no overview");
}

/// CP-M4-R1 S2-2: the budget that sends the switcher back while Alt is held closes it without
/// a choice, and Alt+Tab is the policy's cycle at once (ADR-027 decision 12's table), Alt
/// still held: Tab no longer goes to a switcher that is gone.
#[test]
fn the_switcher_sent_back_while_alt_is_held_closes_and_tab_is_the_policys() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let output = fixture.output_id();
    fixture.bypass_trial_markers();
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_TAB]);
    assert_eq!(
        fixture.state().overview_shown(),
        Some((Mode::Switcher, output))
    );
    assert!(
        fixture
            .state_mut()
            .scene_at(output, later(100))
            .overview
            .is_some()
    );
    let before = fixture.state().window_focus();

    overrun(&mut fixture, output, PassKind::MipGen, Effect::Switcher);

    assert_eq!(
        fixture.state().overview_shown(),
        None,
        "the switcher closes"
    );
    assert_eq!(fixture.state().window_focus(), before, "nothing was chosen");
    fixture.key_combo(&[KEY_TAB]);
    assert_eq!(fixture.state().overview_shown(), None);
    assert_ne!(
        fixture.state().window_focus(),
        before,
        "Alt+Tab is the policy's cycle, Alt still held"
    );
    fixture.key(KEY_LEFTALT, false);
    assert_eq!(fixture.state().overview_shown(), None);
}

/// CX5-3 (J-6288): a declared effect draws a squeeze only while squeezimize may run, whatever
/// its mark says of its paths. An effect marked as the default package's zoom (whose own paths
/// are none) with the default squeezimize's body squeezes a window it hides while squeezimize
/// may run; once a device loss during squeezimize's trial quarantined it, the same effect is
/// admitted all the same (nothing of its own to gate) and draws the window unsqueezed.
#[test]
fn a_declared_squeeze_is_drawn_only_while_squeezimize_may_run() {
    use koke_policy::contract::Effect as BuiltIn;

    use super::heavy_paths_of;
    use crate::app::effects::declared::default_package;
    use crate::app::policy::declarations::effects::EffectSet;
    use crate::fx::{
        DeclaredChoice, EffectKind, EffectParams, TransitionChoice, TransitionSpec, Trigger,
    };

    for quarantined in [false, true] {
        let mut fixture = Fixture::new().expect("a fixture");
        let _dir = with_markers(&mut fixture);
        let mut client = fixture.connect().expect("a client");
        let (_, id) = one_window(&mut fixture, &mut client);
        let output = fixture.output_id();
        let state = fixture.state_mut();
        if quarantined {
            assert!(state.admit_heavy(Effect::Squeezimize, later(0)));
            state.effects_device_lost();
            assert!(!state.effects().may_run(Effect::Squeezimize));
        }
        let mut declarations = default_package::declarations();
        let marked = declarations
            .iter_mut()
            .find(|d| d.stands_for == Some(BuiltIn::Squeezimize))
            .expect("the default squeezimize");
        marked.stands_for = Some(BuiltIn::Zoom);
        let marked = marked.clone();
        assert!(heavy_paths_of(&marked).is_empty(), "the zoom's paths");
        state
            .policy
            .declarations_mut()
            .declare_effects(EffectSet::of(declarations));
        state.follow_declared_effects();
        let target = Rect::new(
            Point::new(400.0, 700.0),
            Size::new(40.0, 20.0).expect("a size"),
        )
        .expect("a rect");
        let spec = TransitionSpec {
            effect: EffectKind::Squeezimize,
            duration: Duration::from_millis(400),
            curve: koke_anim::Curve::wf_linear(),
            params: Some(EffectParams::Squeezimize {
                target: Some(target),
            }),
        };
        let choice = TransitionChoice::Declared(DeclaredChoice {
            effect: marked.id.0,
            otherwise: Box::new(TransitionChoice::AtOnce),
            timing: Some(spec),
            context: None,
        });
        let choice = state.with_start_context(id, Trigger::Minimize, false, choice);
        assert!(
            matches!(choice, TransitionChoice::Declared(_)),
            "{choice:?}"
        );
        let now = MonotonicClock.now();
        assert!(
            state.admit_declared(&marked, now),
            "nothing of its own to gate"
        );
        state.fx_mut().hide(id, &choice, now);
        let halfway = now.checked_add(Duration::from_millis(200)).expect("a time");
        let scene = state.scene_at(output, halfway);
        let visual = &scene.windows[0].visual;
        assert_eq!(
            visual.as_ref().and_then(|v| v.squeeze).is_some(),
            !quarantined,
            "quarantined {quarantined}: {visual:?}"
        );
    }
}
