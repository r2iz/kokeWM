// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: simulations on a resize (U2, CX8-1): the rule's pick at a resize start grabs the mesh
//! where the pointer is, the resize's places (as the client takes the sizes) reach it through
//! its `resize` entry, and the release lets it go at the resize's end; a cancel, the window
//! going, its output going, a place of the policy and a move after a resize (or a resize after
//! a move) keep the mesh on the window's rectangle.

use std::sync::Arc;
use std::time::Duration;

use koke_anim::{SimEntry, SimInput, SimSymbol, SimulationParts};
use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_policy::contract::{
    DeclareSimulation, IrProgram, IrSymbol, SimulationBody, SimulationChoice as RuleChoice,
    SimulationId, SimulationMesh, SimulationRule, SimulationSymbol,
};
use koke_time::{Clock as _, MonoTime};

use crate::app::clock::MonotonicClock;
use crate::app::policy::bridge::Effect;
use crate::app::policy::declarations::simulations::SimulationSet;
use crate::fx::sim_programs as programs;
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, BTN_RIGHT, KEY_LEFTMETA};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rectangle")
}

fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// A fixture with one client and its window (64x48) at (`x`, `y`), its markers bypassed and
/// its effects as configured.
fn one_window_at(
    fixture: Fixture,
    x: f64,
    y: f64,
) -> (Fixture, TestClient, ClientToplevel, WindowId) {
    let mut fixture = fixture;
    fixture.bypass_trial_markers();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let id = fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .next()
        .expect("a window");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(x, y, 64.0, 48.0))));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("acked");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.state_mut().animate_as_configured();
    (fixture, client, toplevel, id)
}

/// Presses `button` at `from` with Mod held and moves the pointer through `path`, the button
/// left down.
fn mod_press(fixture: &mut Fixture, button: u32, from: (f64, f64), path: &[(f64, f64)]) {
    fixture.key(KEY_LEFTMETA, true);
    fixture.pointer_at(from.0, from.1);
    fixture.button(button, true);
    fixture.key(KEY_LEFTMETA, false);
    for &(x, y) in path {
        fixture.pointer_at(x, y);
    }
}

/// The client takes the size of the configure it received last.
fn take_last_size(fixture: &mut Fixture, client: &mut TestClient, toplevel: ClientToplevel) {
    fixture.roundtrip(client).expect("a roundtrip");
    let &(serial, configure) = client.configures(toplevel).last().expect("a configure");
    client.ack_configure(toplevel, serial).expect("acked");
    let (width, height) = configure.size;
    client
        .attach_shm(toplevel, ShmContents::SizedPattern { width, height })
        .expect("committed");
    fixture.roundtrip(client).expect("a roundtrip");
}

/// The policy's declared simulations are `set` (a host of the fourth stage's batch).
fn declare(fixture: &mut Fixture, set: SimulationSet) {
    let state = fixture.state_mut();
    let declarations = state.policy.declarations_mut();
    declarations.fourth_stage_declared();
    declarations.declare_simulations(set);
    state.follow_declared_simulations();
}

fn wire_symbol(symbol: SimSymbol) -> SimulationSymbol {
    use SimSymbol as S;
    use SimulationSymbol as W;
    match symbol {
        S::RestLeft => W::RestLeft,
        S::RestTop => W::RestTop,
        S::RestRight => W::RestRight,
        S::RestBottom => W::RestBottom,
        S::AnchorX => W::AnchorX,
        S::AnchorY => W::AnchorY,
        S::PointerX => W::PointerX,
        S::PointerY => W::PointerY,
        S::PointerVelocityX => W::PointerVelocityX,
        S::PointerVelocityY => W::PointerVelocityY,
        S::Dt => W::Dt,
        S::Scale => W::Scale,
    }
}

/// `parts` as a policy declares them, of id 1.
fn declaration(parts: &SimulationParts, settle_ms: u32) -> DeclareSimulation {
    let program = |entry: SimEntry| {
        parts.entries.get(&entry).map(|program| IrProgram {
            code: program.code.clone(),
            inputs: program
                .inputs
                .iter()
                .map(|input| match input {
                    SimInput::Symbol(symbol) => IrSymbol::Simulation(wire_symbol(*symbol)),
                    SimInput::Named(path) => IrSymbol::Config(path.clone()),
                })
                .collect(),
        })
    };
    DeclareSimulation {
        id: SimulationId(1),
        body: Some(SimulationBody {
            f64_slots: parts.f64_slots,
            i32_slots: parts.i32_slots,
            mesh: Some(SimulationMesh {
                position: parts.mesh.position.clone(),
                velocity: parts.mesh.velocity.clone(),
                velocity_unit: parts.mesh.velocity_unit,
            }),
            init: program(SimEntry::Init),
            step: program(SimEntry::Step),
            grab: program(SimEntry::Grab),
            drag: program(SimEntry::Drag),
            release: program(SimEntry::Release),
            resize: program(SimEntry::Resize),
            scale: program(SimEntry::Scale),
            jump: program(SimEntry::Jump),
            reach: parts.reach as f32,
            settle_ms: Some(settle_ms),
        }),
        default_package: false,
    }
}

/// A user's simulation whose `resize` marks the mesh: its first control point's x is the rest
/// rectangle's right edge (its other entries keep the mesh as `init` put it), for every
/// window, settling 100 ms after a release.
fn marking() -> SimulationSet {
    let mut resize = programs::writer(SimEntry::Resize);
    let right = resize.symbol(SimSymbol::RestRight);
    resize.store(0, right);
    let mut entries = programs::still().to_vec();
    entries.push(resize.done());
    let parts = programs::hand(entries, 1.0);
    SimulationSet::of(
        [Arc::new(declaration(&parts, 100))],
        vec![SimulationRule {
            window_match: None,
            choice: RuleChoice::Simulation(SimulationId(1)),
            enabled_by_config: None,
        }],
    )
}

/// Frames of the fixture's output every 16 ms from `t` until window `id` no longer wobbles
/// (at most 400); the last frame's time.
fn frames_until_rest(fixture: &mut Fixture, id: WindowId, t: MonoTime) -> MonoTime {
    let output = fixture.output_id();
    let mut t = t;
    for _ in 0..400 {
        t = after(t, 16);
        fixture.state_mut().fx_mut().begin_frame(output, t);
        if !fixture.state().fx().wobbles(id) {
            break;
        }
    }
    t
}

/// U2 (CX8-1): a user's simulation picked as the pointer resizes a window: its mesh is
/// grabbed as the resize starts, each size the client takes reaches its `resize` entry (the
/// mark is the new right edge), and the release lets it go: it rests on the resized window.
#[test]
fn a_user_simulation_runs_its_resize_entry_as_the_pointer_resizes_the_window() {
    let (mut fixture, mut client, toplevel, id) =
        one_window_at(Fixture::new().expect("a fixture"), 100.0, 100.0);
    declare(&mut fixture, marking());
    mod_press(&mut fixture, BTN_RIGHT, (160.0, 140.0), &[(200.0, 180.0)]);
    assert!(
        fixture.state().fx().holds(id),
        "grabbed as the resize starts"
    );
    take_last_size(&mut fixture, &mut client, toplevel);
    let resized = rect(100.0, 100.0, 104.0, 88.0);
    assert_eq!(fixture.state().windows().rect(id), Some(resized));
    assert_eq!(
        fixture.state().fx().mesh_rect(id),
        Some(resized),
        "the mesh follows"
    );
    let output = fixture.output_id();
    let t = after(MonotonicClock.now(), 20);
    fixture.state_mut().fx_mut().begin_frame(output, t);
    let mesh = fixture.state().fx().mesh_at(id, t).expect("a mesh");
    assert_eq!(
        mesh.points()[0].x(),
        resized.right(),
        "the resize entry ran"
    );
    fixture.button(BTN_RIGHT, false);
    take_last_size(&mut fixture, &mut client, toplevel);
    assert!(
        !fixture.state().fx().holds(id),
        "let go at the resize's end"
    );
    assert!(fixture.state().fx().wobbles(id));
    frames_until_rest(&mut fixture, id, t);
    assert!(!fixture.state().fx().wobbles(id), "it rests");
}

/// U2: the default Wobbly wobbles on a resize: the grabbed corner follows the pointer and the
/// rest of the window springs after it, and once let go it settles on the window's new size.
#[test]
fn the_default_wobbly_wobbles_on_a_resize_and_settles_on_the_new_size() {
    let (mut fixture, mut client, toplevel, id) =
        one_window_at(Fixture::new().expect("a fixture"), 100.0, 100.0);
    fixture.state_mut().hold_the_default_wobbly();
    mod_press(&mut fixture, BTN_RIGHT, (160.0, 140.0), &[(260.0, 220.0)]);
    assert!(
        fixture.state().fx().holds(id),
        "grabbed as the resize starts"
    );
    take_last_size(&mut fixture, &mut client, toplevel);
    let resized = rect(100.0, 100.0, 164.0, 128.0);
    assert_eq!(fixture.state().windows().rect(id), Some(resized));
    let output = fixture.output_id();
    let mut t = MonotonicClock.now();
    let mut off_rest = false;
    for _ in 0..6 {
        t = after(t, 16);
        fixture.state_mut().fx_mut().begin_frame(output, t);
        let bounds = fixture
            .state()
            .fx()
            .mesh_bounds(id, resized, t)
            .expect("a mesh");
        off_rest |= bounds != resized;
    }
    assert!(off_rest, "the mesh springs after the resize");
    fixture.button(BTN_RIGHT, false);
    take_last_size(&mut fixture, &mut client, toplevel);
    assert!(!fixture.state().fx().holds(id));
    assert_eq!(fixture.state().fx().mesh_rect(id), Some(resized));
    frames_until_rest(&mut fixture, id, t);
    assert!(!fixture.state().fx().wobbles(id), "it settles");
}

/// U2: a resize cancelled by the policy lets the mesh go (it settles); a window closed
/// mid-resize takes its mesh with it; a place of the policy mid-resize (the window's output
/// going, or a command) moves the held mesh with the window.
#[test]
fn a_cancel_a_close_and_a_place_mid_resize_keep_the_mesh_on_the_window() {
    // A cancel.
    let (mut fixture, mut client, toplevel, id) =
        one_window_at(Fixture::new().expect("a fixture"), 100.0, 100.0);
    fixture.state_mut().hold_the_default_wobbly();
    mod_press(&mut fixture, BTN_RIGHT, (160.0, 140.0), &[(260.0, 220.0)]);
    take_last_size(&mut fixture, &mut client, toplevel);
    fixture.state_mut().cancel_interactive(id);
    assert!(!fixture.state().fx().holds(id), "cancelled: let go");
    frames_until_rest(&mut fixture, id, MonotonicClock.now());
    assert!(!fixture.state().fx().wobbles(id), "cancelled: it settles");
    fixture.button(BTN_RIGHT, false);

    // A close.
    let (mut fixture, mut client, toplevel, id) =
        one_window_at(Fixture::new().expect("a fixture"), 100.0, 100.0);
    fixture.state_mut().hold_the_default_wobbly();
    mod_press(&mut fixture, BTN_RIGHT, (160.0, 140.0), &[(260.0, 220.0)]);
    assert!(fixture.state().fx().holds(id));
    client.destroy_toplevel(toplevel).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!fixture.state().fx().wobbles(id), "closed: the mesh goes");
    fixture.button(BTN_RIGHT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    // A place of the policy, then the window's output going.
    let (mut fixture, mut client, toplevel, id) =
        one_window_at(Fixture::two_outputs().expect("a fixture"), 1400.0, 300.0);
    fixture.state_mut().hold_the_default_wobbly();
    mod_press(&mut fixture, BTN_RIGHT, (1460.0, 340.0), &[(1500.0, 380.0)]);
    take_last_size(&mut fixture, &mut client, toplevel);
    assert!(fixture.state().fx().holds(id));
    let placed = rect(1500.0, 200.0, 104.0, 88.0);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, placed)));
    assert_eq!(fixture.state().fx().mesh_rect(id), Some(placed), "a place");
    let [_, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    fixture.remove_output(right);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let now = fixture.state().windows().rect(id).expect("the window");
    assert_eq!(
        fixture.state().fx().mesh_rect(id),
        Some(now),
        "its output went"
    );
    fixture.button(BTN_RIGHT, false);
    take_last_size(&mut fixture, &mut client, toplevel);
    let now = fixture.state().windows().rect(id).expect("the window");
    if fixture.state().fx().wobbles(id) {
        assert_eq!(fixture.state().fx().mesh_rect(id), Some(now), "let go");
    }
    frames_until_rest(&mut fixture, id, MonotonicClock.now());
    assert!(!fixture.state().fx().wobbles(id), "it settles");
}

/// U2: a move right after a resize (the mesh still wobbling) grabs the same mesh again, and so
/// does a resize right after a move; each settles on the window's last rectangle.
#[test]
fn a_move_after_a_resize_and_a_resize_after_a_move_go_on_with_the_mesh() {
    let (mut fixture, mut client, toplevel, id) =
        one_window_at(Fixture::new().expect("a fixture"), 100.0, 100.0);
    fixture.state_mut().hold_the_default_wobbly();
    mod_press(&mut fixture, BTN_RIGHT, (160.0, 140.0), &[(260.0, 220.0)]);
    take_last_size(&mut fixture, &mut client, toplevel);
    fixture.button(BTN_RIGHT, false);
    take_last_size(&mut fixture, &mut client, toplevel);
    assert!(
        fixture.state().fx().wobbles(id),
        "the resize's wobble goes on"
    );
    mod_press(
        &mut fixture,
        BTN_LEFT,
        (150.0, 150.0),
        &[(200.0, 170.0), (250.0, 190.0)],
    );
    assert!(fixture.state().fx().holds(id), "the move grabs it again");
    let moved = fixture.state().windows().rect(id).expect("the window");
    assert_eq!(moved, rect(200.0, 140.0, 164.0, 128.0));
    assert_eq!(fixture.state().fx().mesh_rect(id), Some(moved));
    fixture.button(BTN_LEFT, false);
    assert!(
        fixture.state().fx().wobbles(id),
        "the move's wobble goes on"
    );
    mod_press(&mut fixture, BTN_RIGHT, (350.0, 250.0), &[(380.0, 290.0)]);
    assert!(fixture.state().fx().holds(id), "the resize grabs it again");
    take_last_size(&mut fixture, &mut client, toplevel);
    fixture.button(BTN_RIGHT, false);
    take_last_size(&mut fixture, &mut client, toplevel);
    let last = fixture.state().windows().rect(id).expect("the window");
    assert_eq!(last, rect(200.0, 140.0, 194.0, 168.0));
    assert_eq!(fixture.state().fx().mesh_rect(id), Some(last));
    frames_until_rest(&mut fixture, id, MonotonicClock.now());
    assert!(!fixture.state().fx().wobbles(id), "it settles");
}

/// A resize that goes on after something else placed the window (the policy, or the outputs
/// moving it) keeps the held mesh on the window: the sizes the client takes afterwards reach
/// the mesh too, though the resize no longer places the window.
#[test]
fn a_resize_that_goes_on_after_a_place_keeps_the_mesh_on_the_window() {
    // A place of the policy, then the resize goes on.
    let (mut fixture, mut client, toplevel, id) =
        one_window_at(Fixture::new().expect("a fixture"), 100.0, 100.0);
    fixture.state_mut().hold_the_default_wobbly();
    mod_press(&mut fixture, BTN_RIGHT, (160.0, 140.0), &[(200.0, 180.0)]);
    take_last_size(&mut fixture, &mut client, toplevel);
    let placed = rect(300.0, 200.0, 104.0, 88.0);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, placed)));
    assert_eq!(fixture.state().fx().mesh_rect(id), Some(placed), "a place");
    fixture.pointer_at(240.0, 230.0);
    take_last_size(&mut fixture, &mut client, toplevel);
    let now = fixture.state().windows().rect(id).expect("the window");
    assert_ne!(now.size(), placed.size(), "the resize went on");
    assert!(fixture.state().fx().holds(id));
    assert_eq!(
        fixture.state().fx().mesh_rect(id),
        Some(now),
        "the policy placed it: the later sizes reach the mesh"
    );
    fixture.button(BTN_RIGHT, false);
    take_last_size(&mut fixture, &mut client, toplevel);

    // The output moves, the window with it, then the resize goes on.
    let (mut fixture, mut client, toplevel, id) =
        one_window_at(Fixture::new().expect("a fixture"), 100.0, 100.0);
    fixture.state_mut().hold_the_default_wobbly();
    mod_press(&mut fixture, BTN_RIGHT, (160.0, 140.0), &[(200.0, 180.0)]);
    take_last_size(&mut fixture, &mut client, toplevel);
    let output = fixture.output_id();
    let frame = fixture.state().output_frame(output).expect("a frame");
    let moved = koke_geom::OutputFrame::new(
        Point::new(0, 100),
        frame.mode_size(),
        frame.scale(),
        frame.transform(),
    )
    .expect("moved");
    fixture.change_output_of(output, moved);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let now = fixture.state().windows().rect(id).expect("the window");
    assert_ne!(
        now.origin(),
        Point::new(100.0, 100.0),
        "the window followed"
    );
    assert_eq!(
        fixture.state().fx().mesh_rect(id),
        Some(now),
        "the output moved it: the held mesh follows"
    );
    fixture.pointer_at(240.0, 330.0);
    take_last_size(&mut fixture, &mut client, toplevel);
    let now = fixture.state().windows().rect(id).expect("the window");
    assert_eq!(
        fixture.state().fx().mesh_rect(id),
        Some(now),
        "the output moved it: the later sizes reach the mesh"
    );
    fixture.button(BTN_RIGHT, false);
    take_last_size(&mut fixture, &mut client, toplevel);
}

/// A window its client unmaps mid-resize takes its mesh with it; the resize going on over the
/// unmapped window and its end leave no mesh behind once things settle.
#[test]
fn a_window_unmapped_mid_resize_leaves_no_mesh_behind() {
    let (mut fixture, mut client, toplevel, id) =
        one_window_at(Fixture::new().expect("a fixture"), 100.0, 100.0);
    fixture.state_mut().hold_the_default_wobbly();
    mod_press(&mut fixture, BTN_RIGHT, (160.0, 140.0), &[(200.0, 180.0)]);
    take_last_size(&mut fixture, &mut client, toplevel);
    assert!(fixture.state().fx().holds(id));
    client.unmap(toplevel).expect("unmapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_at(240.0, 230.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.button(BTN_RIGHT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!fixture.state().fx().holds(id), "nothing holds it");
    frames_until_rest(&mut fixture, id, MonotonicClock.now());
    assert!(!fixture.state().fx().wobbles(id), "no mesh is left");
}
