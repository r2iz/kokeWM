// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: KO's sample (the wire fixture `overview-sample`) through the app's mapping and the scene
//! model: each mode maps and checks, its programs give the C# reference values bit for bit on
//! the reference's inputs, and one frame of the scene draws them where those values put them.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use koke_geom::{OutputPhysical, Point, Rect, Size};
use koke_ir::Solver;
use koke_policy::contract::{DeclareOverview, OverviewModeId, PolicyWindowId};
use koke_time::MonoTime;
use koke_ui::Animation;

use super::contract::{self, Refusal, SceneChecks, Unmapped};
use super::sample::{self, Reference};
use crate::app::overview::declared::check::{
    Checked, DeclaredMode, ModeError, ProgramName, TOTAL_COST,
};
use crate::app::overview::declared::mode::{
    Action, Closing, Input, ItemId, On, SnapTo, Source, Symbol,
};
use crate::app::overview::declared::scene::{ConfigValues, FrameState, Item, Scene};
use crate::app::policy::declarations::overviews::OverviewCheck;
use crate::fx::CpuMeter;
use crate::wm::groups::GroupId;

/// Every evaluation takes no time.
#[derive(Debug)]
struct NoCpu;

impl CpuMeter for NoCpu {
    fn taken(&self) -> Duration {
        Duration::ZERO
    }
}

/// The name the fixture gives `input`.
fn name(input: &Input) -> String {
    match input {
        Input::Value(v) => format!("value:{v}"),
        Input::Config(path) => format!("config:{path}"),
        Input::Symbol(symbol) => match symbol {
            Symbol::Open => "open",
            Symbol::Index => "index",
            Symbol::Count => "count",
            Symbol::Choice => "choice",
            Symbol::ChoiceMotion => "choice_motion",
            Symbol::DragX => "drag_x",
            Symbol::DragY => "drag_y",
            Symbol::Wheel => "wheel",
            Symbol::OutputWidth => "output_width",
            Symbol::OutputHeight => "output_height",
            Symbol::ItemLeft => "item_left",
            Symbol::ItemTop => "item_top",
            Symbol::ItemRight => "item_right",
            Symbol::ItemBottom => "item_bottom",
            Symbol::Rows => "rows",
            Symbol::Columns => "columns",
        }
        .to_owned(),
    }
}

fn mode_of(id: u32) -> DeclareOverview {
    sample::modes()
        .into_iter()
        .find(|m| m.id.0 == id)
        .unwrap_or_else(|| panic!("no sample mode {id}"))
}

fn bits(values: &[f64]) -> Vec<u64> {
    values.iter().map(|v| v.to_bits()).collect()
}

/// `checked`'s outputs on the reference's named inputs.
fn run(solver: &mut Solver, checked: &Checked, reference: &Reference, outputs: usize) -> Vec<f64> {
    let inputs: Vec<f64> = checked
        .inputs
        .iter()
        .map(|input| reference.input(&name(input)))
        .collect();
    let mut out = vec![f64::NAN; outputs];
    solver
        .run(&checked.program, checked.entry, &mut out, &inputs)
        .unwrap_or_else(|e| panic!("{e:?}"));
    out
}

/// Every sample mode maps onto the scene model and checks; the source, closing, entry-less
/// properties and inputs come over as the fixture declares them.
#[test]
fn every_sample_mode_maps_and_checks() {
    let modes = sample::modes();
    assert_eq!(modes.len(), 4);
    for declare in &modes {
        assert_eq!(SceneChecks.check(declare), Ok(()), "mode {}", declare.id.0);
    }
    let grid = contract::checked(&modes[0], 1).expect("mode 1");
    assert_eq!(grid.properties.source, Source::GroupGrid);
    assert_eq!(grid.properties.closing, Closing::AfterMotionAndAnswer);
    assert!(grid.pointer_chooses);
    assert_eq!(
        grid.background.from_config.as_deref(),
        Some("effects.cube.background")
    );
    assert!(
        grid.inputs
            .iter()
            .any(|i| i.on == On::Click(0) && i.action == Action::ShowUnderPointer)
    );
    let row = contract::checked(&modes[1], 1).expect("mode 2");
    assert_eq!(row.properties.source, Source::GroupRow);
    assert!(row.properties.shows_group_switch);
    let drag = row.drag.as_ref().expect("a drag");
    assert!(matches!(drag.snap, SnapTo::Pages(p) if p.reversed
        && p.period == std::f64::consts::TAU));
    assert_eq!(drag.on_release, Some(Action::ShowGroup));
    assert_eq!(
        drag.scale_y.from_config.as_deref(),
        Some("effects.cube.speed_spin_vert")
    );
    assert!(row.wheel.is_some());
    let cards = contract::checked(&modes[2], 1).expect("mode 3");
    assert!(cards.properties.holds_modifiers);
    assert!(matches!(
        cards.drag.as_ref().map(|d| d.snap),
        Some(SnapTo::Multiple(m)) if m == 220.0
    ));
    assert_eq!(cards.drag.as_ref().and_then(|d| d.on_release), None);
    assert!(cards.inputs.iter().any(|i| i.action == Action::Custom(1)));
    let in_place = contract::checked(&modes[3], 1).expect("mode 4");
    assert_eq!(in_place.properties.source, Source::ShownOutputWindows);
    assert_eq!(in_place.open_animation.value, Animation::None);
}

/// m8-plan 3.3 (W-O; K's inert mapping, J-8481, ends here): a mode's drop and its sends
/// (version 5) map to the mode's inputs, each as declared (the drop on its place, a key's send
/// with its window, its group and `follow`), after the inputs before them; a send as a drag's
/// release, which koke-policy refuses, has no place in the model.
#[test]
fn a_mode_s_drop_and_sends_map_to_their_inputs() {
    use crate::app::overview::declared::mode::{Direction, Send, SendTo, SendWindow};
    use koke_policy::contract::{
        OverviewAction, OverviewInput, OverviewSend, OverviewSendTarget, OverviewSendWindow,
        OverviewTrigger, SnapEdge,
    };
    let send = |window, to, follow| {
        Some(OverviewAction::SendWindow(OverviewSend {
            window: Some(window),
            to: Some(to),
            follow,
        }))
    };
    let plain = mode_of(1);
    let mut fifth = plain.clone();
    let body = fifth.body.as_mut().expect("a body");
    body.inputs.push(OverviewInput {
        on: OverviewTrigger::Drop(0),
        action: send(
            OverviewSendWindow::Dragged,
            OverviewSendTarget::UnderPointer,
            false,
        ),
    });
    body.inputs.push(OverviewInput {
        on: OverviewTrigger::Key("Shift+1".into()),
        action: send(
            OverviewSendWindow::UnderPointer,
            OverviewSendTarget::Number(1),
            true,
        ),
    });
    body.inputs.push(OverviewInput {
        on: OverviewTrigger::Key("Shift+Left".into()),
        action: send(
            OverviewSendWindow::UnderPointer,
            OverviewSendTarget::Direction(SnapEdge::TopLeft),
            false,
        ),
    });
    assert_eq!(SceneChecks.check(&fifth), Ok(()));
    let before = contract::checked(&plain, 1).expect("taken").inputs;
    let inputs = contract::checked(&fifth, 1).expect("taken").inputs;
    assert_eq!(inputs[..before.len()], before[..]);
    let added: Vec<(On, Action)> = (inputs[before.len()..].iter())
        .map(|i| (i.on.clone(), i.action))
        .collect();
    assert_eq!(
        added,
        [
            (
                On::Drop(0),
                Action::Send(Send {
                    window: SendWindow::Dragged,
                    to: SendTo::UnderPointer,
                    follow: false,
                })
            ),
            (
                On::Key("Shift+1".into()),
                Action::Send(Send {
                    window: SendWindow::UnderPointer,
                    to: SendTo::Number(1),
                    follow: true,
                })
            ),
            (
                On::Key("Shift+Left".into()),
                Action::Send(Send {
                    window: SendWindow::UnderPointer,
                    to: SendTo::Direction(Direction::UpLeft),
                    follow: false,
                })
            ),
        ]
    );
    let mut released = mode_of(2);
    if let Some(drag) = released.body.as_mut().and_then(|b| b.drag.as_mut()) {
        drag.on_release = send(
            OverviewSendWindow::UnderPointer,
            OverviewSendTarget::Number(1),
            false,
        );
    }
    assert_eq!(
        contract::checked(&released, 1).err(),
        Some(Refusal::Unmapped(Unmapped::ReleaseSends))
    );
}

/// The scene model's typed refusals are the declaration's: a frame program koke-ir refuses,
/// one past its cost, a mode past the expanded cost; and what has no place in the model.
#[test]
fn the_scene_model_s_refusals_are_the_declaration_s() {
    let mut broken = mode_of(1);
    let body = broken.body.as_mut().expect("a body");
    body.frame.as_mut().expect("a frame").code = b"KIR1 not a program".to_vec();
    assert!(matches!(
        contract::checked(&broken, 1),
        Err(Refusal::Mode(ModeError::Program {
            program: ProgramName::Frame,
            ..
        }))
    ));
    let detail = SceneChecks.check(&broken).expect_err("refused");
    assert!(detail.starts_with("the frame program"), "{detail}");

    let mut no_body = mode_of(1);
    no_body.body = None;
    assert_eq!(
        contract::checked(&no_body, 1).err(),
        Some(Refusal::Unmapped(Unmapped::NoBody))
    );
}

/// The C# reference values of each sample mode (the fixture's `reference`): its frame program
/// and its values' targets, as the app maps them and the scene model checks them, run on the
/// reference's inputs (by name) to its outputs bit for bit.
#[test]
fn the_sample_s_programs_give_the_csharp_reference_values_bit_for_bit() {
    let mut solver = Solver::default();
    let references = sample::references();
    assert_eq!(references.len(), 8);
    for (n, reference) in references.iter().enumerate() {
        let mode = contract::checked(&mode_of(reference.mode), 1)
            .unwrap_or_else(|e| panic!("reference {n}: {e}"));
        let want = &reference.outputs;
        let got = run(&mut solver, &mode.frame, reference, want.len());
        assert_eq!(bits(&got), bits(want), "reference {n}: {got:?}");
        let targets = reference.targets.clone();
        let checked: Vec<&Checked> = (mode.mode_values.iter())
            .chain(&mode.item_values)
            .map(|v| &v.target)
            .collect();
        assert_eq!(checked.len(), targets.len(), "reference {n}");
        for (target, want) in checked.into_iter().zip(targets) {
            let got = run(&mut solver, target, reference, 1);
            assert_eq!(got[0].to_bits(), want.to_bits(), "reference {n}'s target");
        }
    }
}

/// O4 (DEF): the default package's four modes (the wire fixture `overview-default`) map onto the
/// scene model and pass `DeclaredMode::check` (each program's cost, the expanded total of
/// 65,536, the limits), each the default package's, with today's sources and closings.
#[test]
fn every_default_package_mode_maps_and_checks() {
    let modes = sample::default_modes();
    assert_eq!(modes.len(), 4);
    let mut kinds = Vec::new();
    for declare in &modes {
        assert_eq!(SceneChecks.check(declare), Ok(()), "mode {}", declare.id.0);
        assert!(declare.default_package, "mode {}", declare.id.0);
        let mode = contract::checked(declare, 1).expect("the mode checks");
        assert!(mode.total_cost <= TOTAL_COST, "mode {}", declare.id.0);
        let p = mode.properties;
        kinds.push((p.source, p.closing, p.shows_group_switch, p.holds_modifiers));
    }
    // Today's: the expo's zoom and the cube's turn show the group switch
    // (`State::overview_shows_group_switch`), the switchers hold the modifiers, and so does the
    // expo, whose keys today's matches whatever the modifiers (AU-1).
    assert_eq!(
        kinds,
        [
            (Source::GroupGrid, Closing::AfterMotion, true, true),
            (Source::GroupRow, Closing::AfterMotionAndAnswer, true, false),
            (Source::OutputWindows, Closing::AtOnce, false, true),
            (Source::ShownOutputWindows, Closing::AtOnce, false, true),
        ]
    );
}

/// O4 (DEF): the C# reference values of the default package's modes at fixed times (the
/// fixture's `reference`), run through the app's mapping and checks, bit for bit.
#[test]
fn the_default_package_s_programs_give_the_csharp_reference_values_bit_for_bit() {
    let mut solver = Solver::default();
    let modes = sample::default_modes();
    let references = sample::default_references();
    assert_eq!(references.len(), 11);
    for (n, reference) in references.iter().enumerate() {
        let declare = (modes.iter())
            .find(|m| m.id.0 == reference.mode)
            .unwrap_or_else(|| panic!("reference {n}: no mode {}", reference.mode));
        let mode = contract::checked(declare, 1).unwrap_or_else(|e| panic!("reference {n}: {e}"));
        let want = &reference.outputs;
        let got = run(&mut solver, &mode.frame, reference, want.len());
        assert_eq!(bits(&got), bits(want), "reference {n}: {got:?}");
        let checked: Vec<&Checked> = (mode.mode_values.iter())
            .chain(&mode.item_values)
            .map(|v| &v.target)
            .collect();
        assert_eq!(checked.len(), reference.targets.len(), "reference {n}");
        for (target, want) in checked.into_iter().zip(&reference.targets) {
            let got = run(&mut solver, target, reference, 1);
            assert_eq!(got[0].to_bits(), want.to_bits(), "reference {n}'s target");
        }
    }
}

/// The reference's config numbers.
struct ReferenceConfig(BTreeMap<String, f64>);

impl ConfigValues for ReferenceConfig {
    fn number(&self, path: &str) -> Option<f64> {
        self.0.get(path).copied()
    }
    fn color(&self, _: &str) -> Option<u32> {
        None
    }
    fn animation(&self, _: &str) -> Option<Animation> {
        None
    }
}

fn rect(edges: [f64; 4]) -> Rect<f64, OutputPhysical> {
    Rect::new(
        Point::new(edges[0], edges[1]),
        Size::new(edges[2] - edges[0], edges[3] - edges[1]).expect("a size"),
    )
    .expect("a rect")
}

/// One frame of the scene of each sample mode on the reference's inputs (its items COUNT of
/// the mode's source, the one at INDEX of the reference's rectangle): the reference's node is
/// drawn with the reference's homography, tint and depth bit for bit. The driven values are
/// Fresh at their targets (the first frame), so the references whose value inputs are their
/// targets' outputs are the ones a scene reproduces (seven of the eight).
#[test]
fn one_frame_of_the_scene_draws_the_sample_where_the_csharp_values_put_it() {
    let mut drawn = 0;
    for (n, reference) in sample::references().iter().enumerate() {
        let declare = mode_of(reference.mode);
        let mode = Rc::new(contract::checked(&declare, 1).expect("checks"));
        let targets = &reference.targets;
        let values: Vec<f64> = (0..targets.len())
            .map(|v| reference.input(&format!("value:{v}")))
            .collect();
        if bits(&values) != bits(targets) {
            continue;
        }
        let configs = (reference.inputs.iter())
            .filter_map(|(k, v)| Some((k.strip_prefix("config:")?.to_owned(), *v)))
            .collect();
        let mut scene = Scene::open(Rc::clone(&mode), &ReferenceConfig(configs));
        let edges =
            ["item_left", "item_top", "item_right", "item_bottom"].map(|k| reference.input(k));
        let count = reference.input("count") as usize;
        let windows = matches!(
            mode.properties.source,
            Source::OutputWindows | Source::ShownOutputWindows
        );
        let items: Vec<Item> = (0..count)
            .map(|k| Item {
                id: if windows {
                    ItemId::Window(PolicyWindowId {
                        index: k as u32 + 1,
                        generation: 0,
                    })
                } else {
                    ItemId::Group(GroupId(k as u32 + 1))
                },
                edges,
                content: rect(edges),
            })
            .collect();
        let state = FrameState {
            open: reference.input("open"),
            choice: reference.input("choice"),
            choice_motion: reference.input("choice_motion"),
            drag_x: reference.input("drag_x"),
            drag_y: reference.input("drag_y"),
            wheel: reference.input("wheel"),
            output_width: reference.input("output_width"),
            output_height: reference.input("output_height"),
            output_rect: edges,
            rows: reference.input("rows"),
            columns: reference.input("columns"),
        };
        let at = MonoTime::from_since_origin(Duration::from_secs(1));
        let frame = scene.evaluate(at, &state, &items, &NoCpu);
        let template = &mode.templates[0];
        let index = reference.input("index") as usize;
        let node = (frame.nodes.iter())
            .find(|node| match node.item {
                Some((i, _)) => template.for_each && i == index,
                None => !template.for_each,
            })
            .unwrap_or_else(|| panic!("reference {n}: its node is drawn"));
        let want = &reference.outputs;
        let rows: Vec<f64> = node.transform.rows().into_iter().flatten().collect();
        assert_eq!(
            bits(&rows),
            bits(&want[template.transform..template.transform + 9]),
            "reference {n}'s homography"
        );
        // J-6706: the homography takes the node's unit square: its far corner is (1, 1)'s.
        let h = node.transform.rows();
        let w = h[2][0] + h[2][1] + h[2][2];
        let far = node.quad.corners()[2];
        assert!(
            ((h[0][0] + h[0][1] + h[0][2]) / w - far.x()).abs() < 1e-6
                && ((h[1][0] + h[1][1] + h[1][2]) / w - far.y()).abs() < 1e-6,
            "reference {n}: the unit square's far corner at {far:?}"
        );
        if let Some(tint) = template.tint {
            assert_eq!(
                bits(&[node.tint.brightness, node.tint.alpha]),
                bits(&want[tint..tint + 2]),
                "reference {n}'s tint"
            );
        }
        if let Some(depth) = template.depth {
            assert_eq!(
                node.depth.to_bits(),
                want[depth].to_bits(),
                "reference {n}'s depth"
            );
        }
        drawn += 1;
    }
    assert_eq!(drawn, 7);
}

/// A mode checked as kokeWM's revision of its id carries both.
#[test]
fn a_checked_mode_carries_kokewm_s_revision() {
    let mode: DeclaredMode = contract::checked(&mode_of(2), 7).expect("checks");
    assert_eq!((mode.id, mode.revision), (2, 7));
    assert_eq!(OverviewModeId(mode.id), mode_of(2).id);
}

/// m7-plan 4.8 (J-6684): each of the sample's modes holds the copy's default tier's condition
/// (finite and projecting at the fixed states and times over the reference world).
#[test]
fn every_sample_mode_holds_the_default_tier_s_condition() {
    for mode in sample::modes() {
        assert_eq!(
            super::sound_for_default_tier(&mode),
            Ok(()),
            "mode {}",
            mode.id.0
        );
    }
}

/// The same for the default package's four modes (`overview-default`): the copy keeps them in
/// its default tier once stage 3 ships them.
#[test]
fn every_default_package_mode_holds_the_default_tier_s_condition() {
    let modes = sample::default_modes();
    assert_eq!(modes.len(), 4);
    for mode in modes {
        assert_eq!(
            super::sound_for_default_tier(&mode),
            Ok(()),
            "mode {}",
            mode.id.0
        );
    }
}

/// CX10-1: a host that refuses a declaration under a fresh id in each batch, with no reset
/// between them, keeps at most [`super::REFUSALS_CAP`] refusals for `kokectl` (the oldest of
/// ids outside the set go first), each detail cut to [`super::REFUSAL_DETAIL_BYTES`]; the
/// refusal of an id in the set stays, and so does the newest. The status tells the set's ids
/// and these, so its rows stay within the set's 16 and the cap.
#[test]
fn refusals_under_fresh_ids_stay_within_their_cap() {
    use koke_policy::contract::{DeclarationKind, DeclarationRefusal, RefusedDeclaration};
    use koke_policy::overview::{InvalidOverview, OverviewChange};
    let in_set = |id: u32| (1..=16).contains(&id);
    let mut modes = super::OverviewModes::default();
    let refusal = |id: u32| RefusedDeclaration {
        kind: DeclarationKind::Overview,
        index: 0,
        detail: "a long detail ".repeat(1_000),
        reason: Some(DeclarationRefusal::Invalid),
        image: Vec::new(),
        slot: None,
        declared_id: Some(id),
        shader: Vec::new(),
    };
    modes.batch(&[], &[refusal(1)], in_set);
    for n in 0..2_000u32 {
        let id = 1_000 + n;
        if n % 2 == 0 {
            let change = OverviewChange::Refused {
                index: 0,
                id: OverviewModeId(id),
                why: InvalidOverview::NoEntry,
            };
            modes.batch(&[change], &[], in_set);
        } else {
            modes.batch(&[], &[refusal(id)], in_set);
        }
    }
    assert!(
        modes.refused.len() <= super::REFUSALS_CAP,
        "{} refusals kept",
        modes.refused.len()
    );
    assert!(
        modes.refused.contains_key(&1),
        "the set's id keeps its refusal"
    );
    assert!(modes.refused.contains_key(&2_999), "the newest stays");
    assert!(
        !modes.refused.contains_key(&1_000),
        "the oldest outside the set goes"
    );
    assert!(
        (modes.refused.values()).all(|(_, detail)| detail.len() <= super::REFUSAL_DETAIL_BYTES),
        "every detail cut"
    );
}
