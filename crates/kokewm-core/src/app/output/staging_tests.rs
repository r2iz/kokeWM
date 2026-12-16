// SPDX-License-Identifier: GPL-3.0-or-later
//! W9#2: an output the TTY stages for its first frame is told of only once it is published
//! (its first frame showed); one discarded (its first frame failed) is told of to no one.

use koke_geom::{GlobalLogical, Point, Rect};
use koke_policy::contract::{
    self, Command, Event, GridCell, GroupDecl, GroupId, HeadIdentity, PolicyOutputId,
};
use smithay::output::{Output, PhysicalProperties, Subpixel};

use crate::app::policy::bridge::{self, Effect};
use crate::app::redraw::DamageCause;
use crate::output::configure::HeadId;
use crate::testkit::client::TestClient;
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The monitor of the two-output fixture on `connector`, as it comes back.
fn monitor(connector: &str) -> Output {
    Output::new(
        connector.into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "kokeWM".into(),
            model: "fixture".into(),
            serial_number: String::new(),
        },
    )
}

/// How many times the policy was told of the outputs since its `since`th event.
fn outputs_told(fixture: &Fixture, since: usize) -> usize {
    fixture.state().policy_events()[since..]
        .iter()
        .filter(|event| matches!(event, Event::OutputsChanged(_)))
        .count()
}

/// A window homed on the left monitor, which went (it waits on the right one): the left one
/// is staged, its first frame's scene is built, and the frame fails, so it is discarded: the
/// policy is not told of the outputs, and the window does not move (the built-in policy would
/// take it home onto the staged output, and the discard would take it back). Staged again,
/// the left output is told of once it is published, not before.
#[test]
fn a_staged_output_is_told_only_once_lit() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
    let [window] = ids[..] else {
        panic!("one window");
    };
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let size = fixture
        .state()
        .windows()
        .rect(window)
        .expect("placed")
        .size();
    let on_left = Rect::<f64, GlobalLogical>::new(Point::new(100.0, 100.0), size).expect("a rect");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(window, on_left)));
    let left_frame = fixture.state().output_frame(left).expect("its frame");
    fixture.remove_output(left);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state().windows().output_of(window), Some(right));
    assert!(fixture.state().windows().home(window).is_some(), "homed");
    let waiting = fixture.state().windows().rect(window);
    let told = fixture.state().policy_events().len();

    let staged = fixture
        .state_mut()
        .stage_output(monitor("fixture-1"), left_frame, HeadId(0));
    fixture.state_mut().scene_for(staged);
    fixture.state_mut().discard_staged_output(staged);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        outputs_told(&fixture, told),
        0,
        "a discarded output is told to no one: {:?}",
        &fixture.state().policy_events()[told..]
    );
    assert_eq!(
        fixture.state().windows().rect(window),
        waiting,
        "no window moved"
    );
    assert_eq!(fixture.state().windows().output_of(window), Some(right));
    assert!(
        fixture.state().windows().home(window).is_some(),
        "its home kept"
    );

    let told = fixture.state().policy_events().len();
    let lit = fixture
        .state_mut()
        .stage_output(monitor("fixture-1"), left_frame, HeadId(0));
    fixture.state_mut().scene_for(lit);
    assert_eq!(
        outputs_told(&fixture, told),
        0,
        "not before it is published"
    );
    fixture.state_mut().publish_output(lit);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(outputs_told(&fixture, told), 1, "told once it is published");
}

/// A staged output's first frame was drawn before the windows and the policy followed it:
/// publishing it asks the outputs to draw the scene again, with nothing else changing (no
/// window, no place).
#[test]
fn a_published_output_is_drawn_again() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [_, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let right_frame = fixture.state().output_frame(right).expect("its frame");
    fixture.remove_output(right);
    let staged = fixture
        .state_mut()
        .stage_output(monitor("fixture-2"), right_frame, HeadId(1));
    fixture.state_mut().scene_for(staged);
    let _before = fixture.state_mut().take_redraw();

    fixture.state_mut().publish_output(staged);

    let asked = fixture.state_mut().take_redraw().damage_of(staged);
    assert!(
        asked.is_some_and(|damage| damage.causes().contains(DamageCause::Scene)),
        "the scene is drawn again: {asked:?}"
    );
}

/// One output (`fixture-1`) showing ワークスペース 1 of the two declared for it, with one window
/// in each, at the same place: only the window of 1 is drawn.
fn two_workspaces_on_one_output() -> (Fixture, TestClient) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    for _ in 0..2 {
        fixture.map_toplevel(&mut client).expect("a toplevel");
        fixture.roundtrip(&mut client).expect("a roundtrip");
    }
    let ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
    let [output] = fixture.output_ids()[..] else {
        panic!("one output");
    };
    let group = |id: u32| GroupDecl {
        id: GroupId(id),
        name: format!("{id}"),
        output: Some(HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: "fixture-1".into(),
        }),
        cell: Some(GridCell {
            column: id - 1,
            row: 0,
        }),
    };
    let mut commands = vec![Command::DeclareGroups(vec![group(1), group(2)])];
    for (&id, group) in ids.iter().zip([1, 2]) {
        commands.push(Command::SetGroup {
            id: bridge::policy_window(id),
            group: Some(GroupId(group)),
        });
        commands.push(Command::Place {
            id: bridge::policy_window(id),
            rect: contract::Rect {
                x: 100.0,
                y: 100.0,
                width: 64.0,
                height: 48.0,
            },
            transition: None,
        });
    }
    commands.push(Command::ActivateGroup {
        output: PolicyOutputId(output.0),
        group: GroupId(1),
        transition: None,
    });
    fixture.state_mut().apply_commands(commands, 5);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state_mut().scene_for(output).windows.len(),
        1,
        "the window of the ワークスペース shown"
    );
    (fixture, client)
}

/// CP2's review FGO-2: the only output goes and comes back (a mode change re-adopts it). The
/// ワークスペース follow the staged output only once it is published, so its first frame would
/// draw the windows of every ワークスペース at once: a staged output draws none of the desktop.
#[test]
fn a_staged_output_draws_none_of_the_desktop() {
    let (mut fixture, _client) = two_workspaces_on_one_output();
    let [output] = fixture.output_ids()[..] else {
        panic!("one output");
    };
    let frame = fixture.state().output_frame(output).expect("its frame");
    assert!(
        fixture.state_mut().remove_output(output),
        "the last output went"
    );

    let staged = fixture
        .state_mut()
        .stage_output(monitor("fixture-1"), frame, HeadId(0));
    let scene = fixture.state_mut().scene_for(staged);

    assert_eq!(scene.windows.len(), 0, "a staged output draws no window");
    assert!(scene.lock.is_none());
    fixture.state_mut().publish_output(staged);
    assert_eq!(
        fixture.state_mut().scene_for(staged).windows.len(),
        1,
        "published, it draws the ワークスペース it shows"
    );
}

/// CP2's review FGO-2: a staged output of a locked session draws the lock's cover all the
/// same (its first frame shows none of the desktop either way).
#[test]
fn a_staged_output_of_a_locked_session_draws_the_lock() {
    let (mut fixture, _client) = two_workspaces_on_one_output();
    let mut locker = fixture.connect().expect("a lock client");
    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    let [output] = fixture.output_ids()[..] else {
        panic!("one output");
    };
    assert!(fixture.state_mut().scene_lock(output).is_some(), "locked");
    let frame = fixture.state().output_frame(output).expect("its frame");
    assert!(
        fixture.state_mut().remove_output(output),
        "the last output went"
    );

    let staged = fixture
        .state_mut()
        .stage_output(monitor("fixture-1"), frame, HeadId(0));
    let scene = fixture.state_mut().scene_for(staged);

    assert!(scene.lock.is_some(), "the lock's cover on a staged output");
    assert_eq!(scene.windows.len(), 0);
}
