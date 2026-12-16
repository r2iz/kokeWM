// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the overview modes a host of the fourth stage declares (O1; m7-plan 4.6, 4.8, 4.9,
//! 4.11; m7-stage4-freeze 1.4, 3): KO's sample as the C# host sends it (the wire fixture
//! `overview-sample`) taken into the set, a body the scene model refuses told by its id with
//! the one before kept, kokeWM's revisions (monotone, a hot reload's the same), a reset's
//! forgets, the cap across batches, the declared copy's tiers written and read back, the
//! hand-over, a mode's frame from the world, the CPU watch and `kokectl effects status`; the
//! default package's four modes (`overview-default`, O4) through the copy to the next start.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use koke_ipc::{Request, Response, reply};
use koke_policy::contract::{
    Command, DeclarationKind, DeclarationRefusal, DeclareOverview, Event, GridCell, GroupDecl,
    GroupId as PolicyGroupId, OverviewModeId, PolicyOutputId, ToPolicy,
};
use koke_policy::overview::MAX_OVERVIEW_MODES;

use super::Hosted;
use crate::app::overview::declared::facts::{self, draw_paths};
use crate::app::overview::modes::{ItemId, OpenState, View, sample};
use crate::app::policy::bridge::policy_window;
use crate::app::policy::remote::RemoteLimits;
use crate::fx::CpuMeter;
use crate::testkit::fixture::Fixture;
use crate::wm::groups::GroupId;

fn hosted(version: u32) -> Hosted {
    Hosted::speaking(
        Fixture::new().expect("a fixture"),
        RemoteLimits::default(),
        version,
    )
}

/// The sample's batch: a reset and its four modes.
fn sample_batch() -> Vec<Command> {
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(
        sample::modes()
            .into_iter()
            .map(|m| Command::DeclareOverview(Box::new(m))),
    );
    batch
}

/// The sample's mode `id`.
fn mode(id: u32) -> DeclareOverview {
    sample::modes()
        .into_iter()
        .find(|m| m.id.0 == id)
        .expect("a sample mode")
}

/// The sample's mode 1 of another background.
fn mode_1_of(background: u32) -> Command {
    let mut declare = mode(1);
    declare.body.as_mut().expect("a body").background = background;
    Command::DeclareOverview(Box::new(declare))
}

/// The sample's mode 1 whose frame program is none koke-ir takes.
fn broken() -> Command {
    let mut declare = mode(1);
    let body = declare.body.as_mut().expect("a body");
    body.frame.as_mut().expect("a frame").code = b"KIR1 not a program".to_vec();
    Command::DeclareOverview(Box::new(declare))
}

fn forget(id: u32) -> Command {
    Command::DeclareOverview(Box::new(DeclareOverview {
        id: OverviewModeId(id),
        body: None,
        default_package: false,
        revision: 0,
    }))
}

/// Whether a change of its output ends mode `id` held by `hosted` (its scene's facts).
fn ends_on_output_change(id: u32, hosted: &Hosted) -> bool {
    let mode = (hosted.fixture.state().declared_overviews)
        .held(OverviewModeId(id))
        .expect("held");
    facts::ends_on_output_change(&mode.templates)
}

/// The modes kokeWM tells: (id, revision), and where they come from.
fn held(fixture: &Fixture) -> (Vec<(u32, Option<u64>)>, &'static str) {
    let state = fixture.state();
    (
        state
            .overview_modes_status()
            .into_iter()
            .map(|m| (m.id, m.revision))
            .collect(),
        state.overview_source_name(),
    )
}

fn status(fixture: &Fixture) -> Vec<reply::OverviewModeState> {
    fixture.state().overview_modes_status()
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

/// The background of the policy's mode `id`.
fn background(fixture: &Fixture, id: u32) -> Option<u32> {
    let state = fixture.state();
    let set = state.policy.declarations().overviews();
    set.mode(OverviewModeId(id))
        .and_then(|d| d.body.as_ref())
        .map(|b| b.background)
}

/// The C# host's sample: taken without a refusal and told by `kokectl` as the policy's, each
/// of kokeWM's revision 1 with its source and its draw paths.
#[test]
fn a_stage_4_host_s_sample_modes_are_held_and_told() {
    let mut hosted = hosted(4);
    // J-7033: welcomed, no batch yet: the keys open today's modes (the built-ins stand in).
    assert_eq!(held(&hosted.fixture), (vec![], "none"), "none declared");
    hosted.send(sample_batch());
    assert_eq!(refusals(&mut hosted), []);
    let told: Vec<(u32, Option<u64>, String, Vec<String>)> = status(&hosted.fixture)
        .into_iter()
        .map(|m| (m.id, m.revision, m.source, m.draw_paths))
        .collect();
    let paths = |p: &[&str]| p.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        told,
        [
            (1, Some(1), "group_grid".into(), paths(&["expo"])),
            (2, Some(1), "group_row".into(), paths(&["cube"])),
            (3, Some(1), "output_windows".into(), paths(&["switcher"])),
            (4, Some(1), "shown_output_windows".into(), paths(&[])),
        ]
    );
    assert_eq!(hosted.fixture.state().overview_source_name(), "declared");
}

/// J-6351: a body the scene model refuses is told by its place and id (OVERVIEW, INVALID) and
/// kept out of the set: the id's body before the batch stays, of its revision, and `kokectl`
/// tells the refusal until a declaration of the id is taken.
#[test]
fn a_body_the_scene_refuses_is_told_by_its_id_and_the_one_before_stays() {
    let mut hosted = hosted(4);
    hosted.send(sample_batch());
    let _ = refusals(&mut hosted);
    hosted.send(vec![mode_1_of(0x102030ff), broken()]);
    assert_eq!(
        refusals(&mut hosted),
        [(
            DeclarationKind::Overview,
            1,
            Some(DeclarationRefusal::Invalid),
            Some(1)
        )]
    );
    assert_eq!(background(&hosted.fixture, 1), Some(255), "the body before");
    let one = status(&hosted.fixture).remove(0);
    assert_eq!((one.id, one.revision), (1, Some(1)));
    let refused = one.refused.expect("the refusal told");
    assert!(refused.starts_with("the frame program"), "{refused}");
    hosted.send(vec![mode_1_of(0x102030ff)]);
    let one = status(&hosted.fixture).remove(0);
    assert_eq!(
        (one.revision, one.refused),
        (Some(2), None),
        "taken: told no more"
    );

    // An id the policy never had a body of kokeWM took is told as refused alone.
    let mut nine = mode(1);
    nine.id = OverviewModeId(9);
    nine.body
        .as_mut()
        .and_then(|b| b.frame.as_mut())
        .expect("a frame")
        .code = Vec::new();
    hosted.send(vec![Command::DeclareOverview(Box::new(nine))]);
    let _ = refusals(&mut hosted);
    let nine = status(&hosted.fixture).pop().expect("mode 9 told");
    assert_eq!((nine.id, nine.revision), (9, None));
    assert!(nine.refused.is_some());
}

/// J-6354: kokeWM's revisions of a mode's id: the same body again is the same revision (a hot
/// reload, the host's own revision of it changed too), another body the next one, and the
/// first body declared again after a forget the next one still (monotone).
#[test]
fn kokewm_counts_a_mode_s_revisions_from_its_bodies() {
    let mut hosted = hosted(4);
    hosted.send(sample_batch());
    hosted.send(sample_batch());
    let mut reloaded = mode(1);
    reloaded.revision += 1;
    hosted.send(vec![Command::DeclareOverview(Box::new(reloaded))]);
    assert_eq!(held(&hosted.fixture).0[0], (1, Some(1)), "the same body");
    hosted.send(vec![mode_1_of(7)]);
    assert_eq!(held(&hosted.fixture).0[0], (1, Some(2)), "another body");
    hosted.send(vec![forget(1)]);
    assert_eq!(held(&hosted.fixture).0[0].0, 2, "forgotten");
    hosted.send(vec![Command::DeclareOverview(Box::new(mode(1)))]);
    assert_eq!(
        held(&hosted.fixture).0[0],
        (1, Some(3)),
        "the first body again: the next"
    );
}

/// A reset forgets the modes the batch does not declare again; the set of a stage-4 host
/// holding none is the policy's (no declared mode), not the copy's.
#[test]
fn a_reset_forgets_what_the_batch_leaves_out() {
    let mut hosted = hosted(4);
    hosted.send(sample_batch());
    hosted.send(vec![
        Command::ResetDeclarations,
        Command::DeclareOverview(Box::new(mode(3))),
    ]);
    assert_eq!(held(&hosted.fixture), (vec![(3, Some(1))], "declared"));
    hosted.send(vec![Command::ResetDeclarations]);
    assert_eq!(held(&hosted.fixture), (vec![], "declared"));
}

/// The cap of 16 modes holds across batches: a batch that would leave more keeps the set
/// before it and refuses each mode it declared.
#[test]
fn more_modes_than_the_cap_across_batches_are_refused() {
    let mut hosted = hosted(4);
    let modes: Vec<Command> = (1..=MAX_OVERVIEW_MODES as u32)
        .map(|id| {
            let mut m = mode(4);
            m.id = OverviewModeId(id);
            Command::DeclareOverview(Box::new(m))
        })
        .collect();
    hosted.send(modes);
    assert_eq!(refusals(&mut hosted), []);
    let mut over = mode(4);
    over.id = OverviewModeId(100);
    hosted.send(vec![Command::DeclareOverview(Box::new(over))]);
    assert_eq!(
        refusals(&mut hosted),
        [(
            DeclarationKind::Overview,
            0,
            Some(DeclarationRefusal::Invalid),
            Some(100)
        )]
    );
    assert_eq!(
        held(&hosted.fixture).0.len(),
        MAX_OVERVIEW_MODES + 1,
        "100 told refused"
    );
    assert_eq!(
        hosted
            .fixture
            .state()
            .policy
            .declarations()
            .overviews()
            .len(),
        MAX_OVERVIEW_MODES
    );
}

/// A host of the third stage cannot declare a mode (koke-policy's gate): nothing is held.
#[test]
fn a_host_before_the_fourth_stage_declares_no_mode() {
    let mut hosted = hosted(3);
    hosted.send(sample_batch());
    assert_eq!(held(&hosted.fixture), (vec![], "none"));
}

/// Waits for `hosted`'s copy to hold a default tier with an overview mode, moving its clock.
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
            .is_some_and(|tier| !tier.overviews.is_empty())
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no default tier of the modes written");
}

/// The declared copy (m7-plan 4.8; 12 の 15 (a)): a stage-4 host's modes are written in the
/// now tier and the default package's in the default tier; the next kokeWM on the same state
/// directory with no host takes the now tier's, with a host of the third stage the default
/// tier's; a fresh state directory and no host: none.
#[test]
fn the_copy_s_tiers_carry_the_modes_to_the_next_start() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut first = hosted(4);
    first.fixture.state_mut().start_declared_copy(state.path());
    let mut batch = sample_batch();
    if let Command::DeclareOverview(declare) = &mut batch[2] {
        declare.default_package = true;
    }
    first.send(batch);
    default_tier_written(&mut first);
    drop(first);

    let mut next = Fixture::new().expect("a fixture");
    next.state_mut().start_declared_copy(state.path());
    assert_eq!(
        held(&next),
        (
            vec![(1, Some(1)), (2, Some(1)), (3, Some(1)), (4, Some(1))],
            "declared"
        ),
        "the now tier with no host"
    );
    let mut third = Hosted::speaking(next, RemoteLimits::default(), 3);
    third.send(vec![Command::ResetDeclarations]);
    assert!(
        third
            .fixture
            .state()
            .policy
            .declarations()
            .overviews()
            .is_empty()
    );
    assert_eq!(
        held(&third.fixture),
        (vec![(2, Some(1))], "default"),
        "the default tier"
    );
    assert!(status(&third.fixture)[0].default_package);

    let fresh = tempfile::tempdir().expect("a state directory");
    let mut empty = Fixture::new().expect("a fixture");
    empty.state_mut().start_declared_copy(fresh.path());
    assert_eq!(held(&empty), (vec![], "none"), "no copy: no mode");
}

/// O4's stage 3 (m7-plan 4.8): the default package's four modes, as a stage-4 host's opening
/// batch declares them beside its effects, reach the copy's default tier (they hold its
/// condition); a kokeWM started anew on the same state directory with its built-ins retired
/// (a session's backend) keeps them with no host (the now tier) and with a host of the third
/// stage (the default tier): the config actions name them and Alt+Tab is the switcher's.
#[test]
fn the_default_package_s_modes_reach_the_default_tier_and_answer_after_a_restart() {
    use crate::app::declared_copy::source::BuiltIns;
    use crate::config::SwitcherKeys;
    let state = tempfile::tempdir().expect("a state directory");
    let mut first = hosted(4);
    first.fixture.state_mut().set_built_ins(BuiltIns::Retired);
    first.fixture.state_mut().start_declared_copy(state.path());
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(
        (crate::app::effects::declared::default_package::declarations().into_iter())
            .map(|d| Command::DeclareEffect(Box::new(d))),
    );
    batch.extend(
        (sample::default_modes().into_iter()).map(|m| Command::DeclareOverview(Box::new(m))),
    );
    first.send(batch);
    default_tier_written(&mut first);
    let tier_ids: Vec<u32> = (first.fixture.state().policy.declared_copy.as_ref())
        .and_then(|copy| copy.default_tier())
        .map(|tier| tier.overviews.iter().map(|m| m.id.0).collect())
        .unwrap_or_default();
    assert_eq!(tier_ids, [1, 2, 3, 4], "the four modes in the default tier");
    drop(first);

    for host in [None, Some(3)] {
        let mut next = Fixture::new().expect("a fixture");
        next.bypass_trial_markers();
        next.state_mut().set_built_ins(BuiltIns::Retired);
        next.state_mut().start_declared_copy(state.path());
        let fixture = match host {
            None => next,
            Some(version) => {
                let mut third = Hosted::speaking(next, RemoteLimits::default(), version);
                third.send(vec![Command::ResetDeclarations]);
                third.fixture
            }
        };
        let state = fixture.state();
        let source = if host.is_some() {
            "default"
        } else {
            "declared"
        };
        assert_eq!(state.overview_source_name(), source, "host {host:?}");
        let named: Vec<Option<u32>> = ["expo", "switcher", "switcher-backward", "fast-switcher"]
            .into_iter()
            .map(|action| state.declared_for_action(action).map(|id| id.0))
            .collect();
        assert_eq!(named, [Some(1), Some(3), Some(3), Some(4)], "host {host:?}");
        assert!(status(&fixture).iter().all(|m| m.default_package));
        assert_eq!(fixture.state().switcher_keys_now(), SwitcherKeys::Switcher);
    }
}

/// ADR-022 decision 15: while the policy is handed over its modes are kept (none of the
/// policy's apply: no copy, no mode), with what the host declares meanwhile, and they are the
/// policy's again, of the same revisions, when it is handed back.
#[test]
fn a_hand_over_keeps_the_modes_and_hands_them_back() {
    let mut hosted = hosted(4);
    hosted.send(sample_batch());
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(held(&hosted.fixture), (vec![], "none"));
    hosted.send(vec![forget(4)]);
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(
        held(&hosted.fixture),
        (vec![(1, Some(1)), (2, Some(1)), (3, Some(1))], "declared")
    );
}

/// GiveUp makes the declarations kokeWM's own: no copy, no mode.
#[test]
fn after_a_give_up_the_policy_s_modes_are_gone() {
    let mut hosted = hosted(4);
    hosted.send(sample_batch());
    hosted.fixture.state_mut().policy_given_up();
    assert_eq!(held(&hosted.fixture), (vec![], "none"));
}

/// Groups 1–3 on the grid's first row and group 4 on its second, the output showing group 2.
fn grid_of_groups(hosted: &mut Hosted) {
    let output = PolicyOutputId(hosted.fixture.output_id().0);
    let cells = [(1, 0, 0), (2, 1, 0), (3, 2, 0), (4, 0, 1)];
    let groups = cells
        .into_iter()
        .map(|(id, column, row)| GroupDecl {
            id: PolicyGroupId(id),
            name: format!("{id}"),
            output: None,
            cell: Some(GridCell { column, row }),
        })
        .collect();
    hosted.send(vec![
        Command::DeclareGroups(groups),
        Command::ActivateGroup {
            output,
            group: PolicyGroupId(2),
            transition: None,
        },
    ]);
}

/// A mode's frame on the output from the world as it is (the modes' world table): the
/// source's items with their stable IDs (the grid row by row; the row from the group shown;
/// the windows front to back, minimized ones too or the shown ones alone), the draw and hit
/// lists of the same frame, and the facts kokeWM derives. An id the set does not hold: none.
#[test]
fn a_mode_s_frame_is_evaluated_from_the_world() {
    let mut hosted = hosted(4);
    hosted.send(sample_batch());
    grid_of_groups(&mut hosted);
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    hosted.map_placed(&mut client, 300.0, 200.0);
    let stacked: Vec<_> = (hosted.fixture.state().windows().stacked())
        .map(|(id, ..)| id)
        .collect();
    let (front, back) = (stacked[0], stacked[1]);
    hosted.send(vec![Command::SetMinimized {
        id: policy_window(back),
        minimized: true,
        transition: None,
    }]);
    let output = hosted.fixture.output_id();
    let open = OpenState {
        open: 1.0,
        ..OpenState::default()
    };
    let grid_ends = ends_on_output_change(1, &hosted);
    let shown_ends = ends_on_output_change(4, &hosted);
    let in_place_paths = (hosted.fixture.state().declared_overviews)
        .held(OverviewModeId(4))
        .map(|m| draw_paths(m.properties.source, &m.templates))
        .expect("held");
    let mut frame = |id: u32| {
        hosted
            .fixture
            .state_mut()
            .declared_overview_frame(OverviewModeId(id), output, &open)
    };
    let ids = |f: &crate::app::overview::modes::ModeFrame| -> Vec<ItemId> {
        f.items.iter().map(|i| i.id).collect()
    };
    let group = |n| ItemId::Group(GroupId(n));
    let window = |id| ItemId::Window(policy_window(id));

    let grid = frame(1).expect("mode 1's frame");
    assert_eq!(ids(&grid), [group(1), group(2), group(3), group(4)]);
    assert_eq!(grid.draws().len(), 4, "a tile each");
    assert!(grid_ends, "the grid's miniatures");
    assert!(
        grid.draws().iter().all(|n| n.panels),
        "the sample's tiles draw the panels"
    );
    assert_eq!(
        grid.background, 0x1a1a_1aff,
        "config.toml's effects.cube.background"
    );
    assert!(
        grid.measured().evaluations >= 4,
        "the run of no item, then each tile"
    );
    let corners = grid.draws()[0].quad.corners();
    let middle = koke_geom::Point::new(
        (corners[0].x() + corners[2].x()) / 2.0,
        (corners[0].y() + corners[2].y()) / 2.0,
    );
    assert_eq!(
        grid.hit(middle).and_then(|h| h.item).map(|(_, id)| id),
        grid.draws()[0].item.map(|(_, id)| id),
        "a tile is hit where it is drawn"
    );
    let row = frame(2).expect("mode 2's frame");
    assert_eq!(
        ids(&row),
        [group(2), group(3), group(1)],
        "from the group shown"
    );
    let all = frame(3).expect("mode 3's frame");
    assert_eq!(ids(&all), [window(front), window(back)], "minimized too");
    let mut corners: Vec<(f64, f64)> = all.items.iter().map(|i| (i.edges[0], i.edges[1])).collect();
    corners.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(
        corners,
        [(0.0, 0.0), (300.0, 200.0)],
        "on the output's logical space"
    );
    let shown = frame(4).expect("mode 4's frame");
    assert_eq!(ids(&shown), [window(front)], "the shown ones");
    assert_eq!(shown.draws().len(), 1, "the windows in place, once");
    assert_eq!(shown.draws()[0].view, View::WindowsInPlace);
    assert!(!shown_ends, "the windows in place go on");
    assert!(in_place_paths.is_empty());
    // The hits are the same frame's nodes, near to far.
    let near: Vec<_> = grid.hits().map(|n| n.item).collect();
    let mut far: Vec<_> = grid.draws().iter().map(|n| n.item).collect();
    far.reverse();
    assert_eq!(near, far);
    assert!(frame(77).is_none());
}

/// Every reading `step` past the one before.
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

/// `kokectl effects status` (or `effects reset`), as the app answers it.
fn ask(fixture: &mut Fixture, request: Request) -> reply::Effects {
    use crate::app::deferred::AppData;
    use crate::app::ipc::{IpcTarget, answer};
    use crate::app::output_change::{OutputChange, OutputChangeError, PowerChange};
    use crate::app::services::RestartError;
    use crate::app::supervisor::{ServiceId, SupervisorError};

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
    match answer(&mut Asks(fixture.state_mut()), request) {
        Response::Ok(value) => reply::decode(value).expect("the effects' reply"),
        other => panic!("{other:?}"),
    }
}

/// The overview's CPU watch (m7-plan 4.11; J-5554) is the existing watch's in `kokectl`: a
/// mode one of whose evaluations takes more than the whole loop's line is stopped (told
/// `cpu` with the effects' and simulations' stops), and `kokectl effects reset` (no name)
/// brings it back.
#[test]
fn a_mode_over_the_loop_s_line_is_stopped_and_told_until_a_reset() {
    let mut hosted = hosted(4);
    hosted.send(sample_batch());
    let output = hosted.fixture.output_id();
    // On the main thread's own CPU clock a frame is far within the share: watched, not stopped.
    let frame = hosted.fixture.state_mut().declared_overview_frame(
        OverviewModeId(3),
        output,
        &OpenState::default(),
    );
    assert!(frame.is_some());
    let told = ask(&mut hosted.fixture, Request::EffectsStatus);
    assert!(
        told.windows
            .iter()
            .any(|w| w.pass == "cpu" && w.declaration == "overview 3 r1"),
        "{:?}",
        told.windows
    );
    hosted
        .fixture
        .state_mut()
        .declared_overviews
        .set_meter(Rc::new(Ticking {
            now: Cell::new(Duration::ZERO),
            step: Duration::from_millis(1),
        }));
    let frame = hosted.fixture.state_mut().declared_overview_frame(
        OverviewModeId(4),
        output,
        &OpenState::default(),
    );
    assert!(frame.is_some());
    let told = ask(&mut hosted.fixture, Request::EffectsStatus);
    assert_eq!(told.overview_source, "declared");
    let four = told.overviews.iter().find(|m| m.id == 4).expect("mode 4");
    assert_eq!(four.stopped.as_deref(), Some("cpu"));
    let stop = told
        .stopped
        .iter()
        .find(|s| s.kind == "overview")
        .expect("the stop");
    assert_eq!(
        (stop.id, stop.revision, stop.reason.as_str()),
        (4, 1, "cpu")
    );

    let reset = ask(&mut hosted.fixture, Request::EffectsReset { effect: None });
    let four = reset.overviews.iter().find(|m| m.id == 4).expect("mode 4");
    assert_eq!(four.stopped, None, "back after the reset");
    assert!(!reset.stopped.iter().any(|s| s.kind == "overview"));
}

/// The host is replaced by one of `version` (its connection ends first).
pub(super) fn reconnect(hosted: &mut Hosted, version: u32) {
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

/// A hot reload is a new host of the fourth stage (J-6354, J-6485): the set the host declared
/// stays while it is away, and the same bodies declared again keep their revisions; a host of
/// the third stage after it leaves no mode of the policy's.
#[test]
fn a_restarted_host_s_same_bodies_keep_their_revisions() {
    let mut hosted = hosted(4);
    hosted.send(sample_batch());
    hosted.send(vec![mode_1_of(7)]);
    let before = vec![(1, Some(2)), (2, Some(1)), (3, Some(1)), (4, Some(1))];
    reconnect(&mut hosted, 4);
    assert_eq!(
        held(&hosted.fixture),
        (before.clone(), "declared"),
        "kept while away"
    );
    let mut batch = sample_batch();
    batch.push(mode_1_of(7));
    hosted.send(batch);
    assert_eq!(
        held(&hosted.fixture),
        (before, "declared"),
        "the same bodies"
    );
    reconnect(&mut hosted, 3);
    assert_eq!(held(&hosted.fixture), (vec![], "none"));
}

/// J-6682 through the sources: the refusals `kokectl` tells are the policy's set's, so they go
/// with it (a give-up, a host of the third stage) and are not told while it is handed over.
#[test]
fn the_policy_s_refusals_go_with_its_set() {
    let refused = |fixture: &Fixture| -> Vec<u32> {
        status(fixture)
            .into_iter()
            .filter(|m| m.refused.is_some())
            .map(|m| m.id)
            .collect()
    };
    let mut given_up = hosted(4);
    given_up.send(sample_batch());
    given_up.send(vec![broken()]);
    assert_eq!(refused(&given_up.fixture), [1]);
    given_up.fixture.state_mut().policy_given_up();
    assert_eq!(status(&given_up.fixture), [], "after a give-up");

    let mut third = hosted(4);
    third.send(sample_batch());
    third.send(vec![broken()]);
    reconnect(&mut third, 3);
    assert_eq!(status(&third.fixture), [], "after a third stage's welcome");

    let mut handed = hosted(4);
    handed.send(sample_batch());
    handed.send(vec![broken()]);
    handed.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(status(&handed.fixture), [], "handed over");
    handed.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(refused(&handed.fixture), [1], "handed back");
}

/// The windows' sources on two outputs (the left at 1.5, the right at 1 beside it): each
/// output's windows alone, their edges on that output's logical space, their content in its
/// physical pixels, hidden ones too (OutputWindows) or the shown ones alone; the windows in
/// place drawn over each output's physical rectangle.
#[test]
fn a_mode_s_window_items_are_its_output_s() {
    let mut hosted = Hosted::speaking(
        Fixture::two_outputs().expect("a fixture"),
        RemoteLimits::default(),
        4,
    );
    hosted.send(sample_batch());
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 100.0, 100.0);
    hosted.map_placed(&mut client, 1400.0, 50.0);
    hosted.map_placed(&mut client, 200.0, 200.0);
    let at = |x: f64| {
        (hosted.fixture.state().windows().stacked())
            .find(|(_, _, p, _)| p.x() == x)
            .map(|(id, ..)| id)
            .expect("a window")
    };
    let (a, b, c) = (at(100.0), at(1400.0), at(200.0));
    hosted.send(vec![Command::SetVisible {
        id: policy_window(c),
        visible: false,
    }]);
    let [left, right] = hosted.fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let rect = |id| hosted.fixture.state().windows().rect(id).expect("placed");
    let (ra, rb) = (rect(a), rect(b));
    let order: Vec<_> = (hosted.fixture.state().windows().stacked())
        .map(|(id, ..)| id)
        .filter(|id| [a, c].contains(id))
        .map(|id| ItemId::Window(policy_window(id)))
        .collect();
    let open = OpenState::default();
    let mut frame = |id: u32, output| {
        hosted
            .fixture
            .state_mut()
            .declared_overview_frame(OverviewModeId(id), output, &open)
            .expect("a frame")
    };
    let ids = |f: &crate::app::overview::modes::ModeFrame| -> Vec<ItemId> {
        f.items.iter().map(|i| i.id).collect()
    };
    let all_left = frame(3, left);
    assert_eq!(ids(&all_left), order, "the left's, the hidden one too");
    let item_a = (all_left.items.iter())
        .find(|i| i.id == ItemId::Window(policy_window(a)))
        .expect("a");
    assert_eq!(
        item_a.edges,
        [100.0, 100.0, 100.0 + ra.width(), 100.0 + ra.height()]
    );
    assert_eq!(
        (
            item_a.content.left(),
            item_a.content.top(),
            item_a.content.width()
        ),
        (150.0, 150.0, ra.width() * 1.5),
        "the left's physical pixels"
    );
    let all_right = frame(3, right);
    assert_eq!(ids(&all_right), [ItemId::Window(policy_window(b))]);
    assert_eq!(
        all_right.items[0].edges,
        [120.0, 50.0, 120.0 + rb.width(), 50.0 + rb.height()],
        "the right's logical space"
    );
    let shown_left = frame(4, left);
    assert_eq!(ids(&shown_left), [ItemId::Window(policy_window(a))]);
    let clip = shown_left.draws()[0].clip;
    assert_eq!((clip.width(), clip.height()), (1920.0, 1200.0));
    let shown_right = frame(4, right);
    assert_eq!(ids(&shown_right), [ItemId::Window(policy_window(b))]);
    let clip = shown_right.draws()[0].clip;
    assert_eq!((clip.width(), clip.height()), (1280.0, 800.0));
}

/// The product path's verifier (O4's stage 3): a fixture whose built-ins are retired as a
/// session's backend retires them, the trial markers bypassed, two windows placed, its host of
/// stage `version` and a copy in `state` if given.
fn retired(
    version: u32,
    state: Option<&std::path::Path>,
) -> (Hosted, crate::testkit::client::TestClient) {
    use crate::app::declared_copy::source::BuiltIns;
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    fixture.state_mut().set_built_ins(BuiltIns::Retired);
    if let Some(state) = state {
        fixture.state_mut().start_declared_copy(state);
    }
    let mut hosted = Hosted::speaking(fixture, RemoteLimits::default(), version);
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    hosted.map_placed(&mut client, 300.0, 200.0);
    (hosted, client)
}

/// A stage-4 host's opening batch with the default package: a reset, its effects and its
/// four overview modes.
fn default_package_batch() -> Vec<Command> {
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(
        (crate::app::effects::declared::default_package::declarations().into_iter())
            .map(|d| Command::DeclareEffect(Box::new(d))),
    );
    batch.extend(
        (sample::default_modes().into_iter()).map(|m| Command::DeclareOverview(Box::new(m))),
    );
    batch
}

/// Alt+Tab, Alt held.
fn alt_tab(fixture: &mut Fixture) {
    use crate::testkit::input_codes::{KEY_LEFTALT, KEY_TAB};
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_TAB]);
}

/// The verifier's V1 (m7-plan 4.8): on the emergency path Alt+Tab is the policy's order; the
/// host's first batch with the default package gives it to the declared switcher at once.
#[test]
fn the_first_default_package_batch_gives_alt_tab_to_the_declared_switcher() {
    use crate::config::SwitcherKeys;
    let (mut hosted, _client) = retired(4, None);
    // Welcomed, its first batch not yet sent: the set is the stage-4 host's (empty).
    assert_eq!(hosted.fixture.state().declared_for_action("switcher"), None);
    assert_eq!(
        hosted.fixture.state().switcher_keys_now(),
        SwitcherKeys::Policy
    );
    hosted.send(default_package_batch());
    assert_eq!(hosted.fixture.state().overview_source_name(), "declared");
    assert_eq!(
        hosted.fixture.state().switcher_keys_now(),
        SwitcherKeys::Switcher
    );
    alt_tab(&mut hosted.fixture);
    let shown = hosted.fixture.state().overview_shown().map(|(m, _)| m);
    assert_eq!(shown, Some(crate::app::overview::Mode::Declared(3)));
}

/// J-7033: a stage-4 host's welcome alone declares no mode: until its first batch the keys
/// open no overview mode on the product path, and `kokectl` tells `emergency`; the batch's
/// modes are `declared`, and a batch that declares none is told `declared` with none.
#[test]
fn a_welcome_before_its_first_batch_is_told_as_the_keys_act() {
    let (mut hosted, _client) = retired(4, None);
    assert_eq!(hosted.fixture.state().declared_for_action("expo"), None);
    assert_eq!(hosted.fixture.state().overview_source_name(), "emergency");
    hosted.send(default_package_batch());
    assert_eq!(hosted.fixture.state().overview_source_name(), "declared");
    hosted.send(vec![Command::ResetDeclarations, forget(1)]);
    assert_eq!(hosted.fixture.state().overview_source_name(), "declared");
}

/// The verifier's V2 (`WithoutDefaultPackage()`): a stage-4 policy that declares its own
/// switcher (the default package's modes as its own, no effects at all, no copy) gets the
/// switcher's default keys as its declared switcher may run; Mod+E opens its expo either way.
#[test]
fn a_policy_s_own_switcher_without_effects_takes_alt_tab() {
    use crate::config::SwitcherKeys;
    let (mut hosted, _client) = retired(4, None);
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(sample::default_modes().into_iter().map(|mut m| {
        m.default_package = false;
        Command::DeclareOverview(Box::new(m))
    }));
    hosted.send(batch);
    let state = hosted.fixture.state();
    assert_eq!(
        state.declared_for_action("switcher").map(|id| id.0),
        Some(3)
    );
    assert_eq!(state.declared_switcher_may_run(), Some(true));
    assert_eq!(state.switcher_keys_now(), SwitcherKeys::Switcher, "Alt+Tab");
    alt_tab(&mut hosted.fixture);
    let shown = hosted.fixture.state().overview_shown().map(|(m, _)| m);
    assert_eq!(shown, Some(crate::app::overview::Mode::Declared(3)));
}

/// The verifier's V3 (m7-plan 4.8, ADR-032 decision 13: a hand-over and a give-up use the
/// default tier): with the copy's default tier, the switcher open from the policy's set ends
/// at the give-up and Alt+Tab opens the default tier's; a hand-over does the same.
#[test]
fn the_default_tier_s_modes_open_through_a_hand_over_and_after_a_give_up() {
    use crate::config::SwitcherKeys;
    use crate::testkit::input_codes::KEY_LEFTALT;
    let dir = tempfile::tempdir().expect("a state directory");
    let (mut hosted, _client) = retired(4, Some(dir.path()));
    hosted.send(default_package_batch());
    default_tier_written(&mut hosted);

    hosted.fixture.state_mut().toggle_policy_fallback();
    hosted.advance(5);
    assert_eq!(hosted.fixture.state().overview_source_name(), "default");
    assert_eq!(
        hosted.fixture.state().switcher_keys_now(),
        SwitcherKeys::Switcher
    );
    alt_tab(&mut hosted.fixture);
    let shown = hosted.fixture.state().overview_shown().map(|(m, _)| m);
    assert_eq!(
        shown,
        Some(crate::app::overview::Mode::Declared(3)),
        "handed over"
    );
    hosted.fixture.key(KEY_LEFTALT, false);
    hosted
        .fixture
        .state_mut()
        .end_overview(crate::app::overview::End::Lock);
    hosted.fixture.state_mut().toggle_policy_fallback();
    hosted.advance(5);
    assert_eq!(hosted.fixture.state().overview_source_name(), "declared");

    alt_tab(&mut hosted.fixture);
    assert!(
        hosted.fixture.state().overview_shown().is_some(),
        "the policy's switcher"
    );
    hosted.fixture.state_mut().policy_given_up();
    assert_eq!(
        hosted.fixture.state().overview_shown(),
        None,
        "the give-up ends it"
    );
    hosted.fixture.key(KEY_LEFTALT, false);
    hosted.advance(5);
    assert_eq!(hosted.fixture.state().overview_source_name(), "default");
    assert_eq!(
        hosted.fixture.state().switcher_keys_now(),
        SwitcherKeys::Switcher
    );
    alt_tab(&mut hosted.fixture);
    let shown = hosted.fixture.state().overview_shown().map(|(m, _)| m);
    assert_eq!(
        shown,
        Some(crate::app::overview::Mode::Declared(3)),
        "given up"
    );
}

/// The verifier's V4 (m7-plan 4.9: an open mode keeps the generation it opened with): a hot
/// reload (the same default package declared anew) while the switcher is open leaves it open,
/// and letting Alt go chooses as before.
#[test]
fn a_hot_reload_while_the_switcher_is_open_leaves_it_open() {
    use crate::app::overview::{Mode, Phase};
    use crate::testkit::input_codes::KEY_LEFTALT;
    let (mut hosted, _client) = retired(4, None);
    hosted.send(default_package_batch());
    alt_tab(&mut hosted.fixture);
    let output = hosted.fixture.output_id();
    assert_eq!(
        hosted.fixture.state().overview_shown(),
        Some((Mode::Declared(3), output))
    );
    hosted.send(default_package_batch());
    assert_eq!(
        hosted.fixture.state().overview_shown(),
        Some((Mode::Declared(3), output)),
        "the reload leaves it open"
    );
    hosted.fixture.key(KEY_LEFTALT, false);
    assert!(
        matches!(
            hosted.fixture.state().overview_phase(),
            Phase::Closing(_) | Phase::Inactive
        ),
        "letting Alt go chooses"
    );
}

/// CP-M7-4 verify (J-7033 across a give-up and a new host): after the give-up the copy's
/// default tier opens and is told `default`; a new stage-4 host's welcome alone takes the
/// copy away and opens nothing, told `emergency` (as the keys act), until its batch declares;
/// a restarted host keeps its set and is told `declared`.
#[test]
fn the_source_name_follows_the_keys_across_a_give_up_and_a_new_welcome() {
    let dir = tempfile::tempdir().expect("a state directory");
    let (mut hosted, _client) = retired(4, Some(dir.path()));
    hosted.send(default_package_batch());
    default_tier_written(&mut hosted);
    let told = |hosted: &Hosted| {
        let state = hosted.fixture.state();
        (
            state.declared_for_action("expo").is_some(),
            state.overview_source_name(),
        )
    };
    assert_eq!(told(&hosted), (true, "declared"));
    hosted.fixture.state_mut().policy_given_up();
    assert_eq!(told(&hosted), (true, "default"), "the give-up");
    reconnect(&mut hosted, 4);
    assert_eq!(told(&hosted), (false, "emergency"), "welcomed, no batch");
    hosted.send(default_package_batch());
    assert_eq!(told(&hosted), (true, "declared"), "its batch");
    reconnect(&mut hosted, 4);
    assert_eq!(told(&hosted), (true, "declared"), "a restart keeps the set");
}
