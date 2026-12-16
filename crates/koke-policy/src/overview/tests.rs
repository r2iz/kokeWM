// SPDX-License-Identifier: GPL-3.0-or-later
//! The shape of an overview mode's declaration (m7-stage4-freeze 1.4, 1.7): each refusal at
//! and around its cap.

use super::{
    InvalidOverview, MAX_ITEM_VALUES, MAX_MODE_VALUES, MAX_OVERVIEW_INPUTS, MAX_TEMPLATES,
    OverviewChange, check,
};
use crate::check::MAX_NAME;
use crate::contract::ui::{UiAnimation, UiSpring};
use crate::contract::{
    ActivationSource, BindingFlags, DeclarationKind, DeclarationRefusal, DeclareOverview,
    EffectPrecision, EffectSymbol, GroupSwitchCause, IrProgram, IrSymbol, OverviewAction,
    OverviewBody, OverviewClosing, OverviewDrag, OverviewEntry, OverviewInput, OverviewModeId,
    OverviewNode, OverviewOpener, OverviewPaging, OverviewPointerEntry, OverviewSnap,
    OverviewSource, OverviewSymbol, OverviewTrigger, OverviewValue, OverviewView, OverviewWheel,
    SimulationSymbol,
};
use crate::limits::{MAX_PROGRAM_BYTES, MAX_PROGRAM_INPUTS};

fn program(inputs: Vec<IrSymbol>) -> IrProgram {
    IrProgram {
        code: b"KIR1".to_vec(),
        inputs,
    }
}

fn spring() -> UiAnimation {
    UiAnimation::Spring(UiSpring {
        response: 0.5,
        damping_fraction: 1.0,
    })
}

fn value(inputs: Vec<IrSymbol>) -> OverviewValue {
    OverviewValue {
        target: Some(program(inputs)),
        animation: Some(spring()),
        precision: EffectPrecision::Fraction,
    }
}

fn node(for_each: bool) -> OverviewNode {
    OverviewNode {
        view: OverviewView::Group,
        for_each,
        transform: 0,
        tint: Some(9),
        panels: true,
        depth: Some(11),
    }
}

fn drag() -> OverviewDrag {
    OverviewDrag {
        scale_x: 0.005,
        scale_y: Some(0.004),
        scale_x_from_config: Some("effects.cube.speed_spin_horiz".into()),
        scale_y_from_config: Some("effects.cube.speed_spin_vert".into()),
        min_y: Some(-0.785),
        max_y: Some(0.785),
        snap_to: Some(OverviewSnap::Pages(OverviewPaging {
            period: std::f64::consts::TAU,
            reversed: true,
        })),
        snap_animation: Some(spring()),
        snap_animation_from_config: Some("effects.cube.opening".into()),
        on_release: Some(OverviewAction::ShowGroup),
    }
}

/// A mode that has every part, each within its caps.
fn body() -> OverviewBody {
    OverviewBody {
        entry: Some(OverviewEntry {
            kind: OverviewOpener::Key("Super+E".into()),
            flags: BindingFlags::default(),
            config_action: Some("expo".into()),
        }),
        source: OverviewSource::GroupGrid,
        closing: OverviewClosing::AfterMotionAndAnswer,
        holds_modifiers: false,
        shows_group_switch: true,
        group_cause: GroupSwitchCause::Expo,
        window_source: ActivationSource::Overview,
        background: 0x1020_30ff,
        nodes: vec![node(true), node(false)],
        frame: Some(program(vec![
            IrSymbol::Overview(OverviewSymbol::Open),
            IrSymbol::Overview(OverviewSymbol::Index),
            IrSymbol::OverviewValue(0),
            IrSymbol::OverviewValue(1),
            IrSymbol::Config("effects.cube.zoom".into()),
            IrSymbol::Config("effects.cube.light".into()),
        ])),
        inputs: vec![
            OverviewInput {
                on: OverviewTrigger::Key("Return".into()),
                action: Some(OverviewAction::ShowGroup),
            },
            OverviewInput {
                on: OverviewTrigger::Click(1),
                action: Some(OverviewAction::ShowUnderPointer),
            },
            OverviewInput {
                on: OverviewTrigger::Release,
                action: Some(OverviewAction::Custom(7)),
            },
        ],
        drag: Some(drag()),
        wheel: Some(OverviewWheel {
            step: 0.1,
            step_from_config: Some("effects.cube.speed_zoom".into()),
            min: 0.0,
            max: 2.0,
        }),
        open_animation: Some(spring()),
        mode_values: vec![value(vec![IrSymbol::Overview(OverviewSymbol::Open)])],
        item_values: vec![value(vec![
            IrSymbol::Overview(OverviewSymbol::Choice),
            IrSymbol::Config("effects.cube.light".into()),
        ])],
        background_from_config: Some("effects.cube.background".into()),
        open_animation_from_config: Some("effects.cube.opening".into()),
        pointer_chooses: true,
    }
}

fn mode(body: OverviewBody) -> DeclareOverview {
    DeclareOverview {
        id: OverviewModeId(3),
        body: Some(body),
        default_package: false,
        revision: 1,
    }
}

fn refused(body: OverviewBody) -> InvalidOverview {
    check(mode(body)).expect_err("refused")
}

#[test]
fn a_mode_within_every_cap_is_taken_as_it_is() {
    let declare = mode(body());
    assert_eq!(check(declare.clone()), Ok(declare));
}

#[test]
fn a_forget_reads_nothing_but_its_id() {
    let forget = DeclareOverview {
        id: OverviewModeId(2),
        body: None,
        default_package: false,
        revision: 0,
    };
    assert_eq!(check(forget.clone()), Ok(forget));
}

#[test]
fn a_body_needs_a_revision() {
    let declare = DeclareOverview {
        revision: 0,
        ..mode(body())
    };
    assert_eq!(check(declare), Err(InvalidOverview::NoRevision));
}

#[test]
fn the_entry_is_required_and_its_names_are_bounded() {
    assert_eq!(
        refused(OverviewBody {
            entry: None,
            ..body()
        }),
        InvalidOverview::NoEntry
    );
    let entry = |kind: OverviewOpener, action: Option<String>| OverviewBody {
        entry: Some(OverviewEntry {
            kind,
            flags: BindingFlags::default(),
            config_action: action,
        }),
        ..body()
    };
    let at_cap = "k".repeat(MAX_NAME);
    let past = "k".repeat(MAX_NAME + 1);
    assert!(
        check(mode(entry(
            OverviewOpener::Key(at_cap.clone()),
            Some(at_cap.clone())
        )))
        .is_ok()
    );
    assert!(matches!(
        refused(entry(OverviewOpener::Key(past.clone()), None)),
        InvalidOverview::Name { bytes, .. } if bytes == MAX_NAME + 1
    ));
    assert!(matches!(
        refused(entry(OverviewOpener::Key(String::new()), None)),
        InvalidOverview::Name { bytes: 0, .. }
    ));
    assert!(matches!(
        refused(entry(
            OverviewOpener::Key("Super+E".into()),
            Some(past.clone())
        )),
        InvalidOverview::Name { .. }
    ));
    let pointer = |modifiers: &str, button: u32| {
        entry(
            OverviewOpener::Pointer(OverviewPointerEntry {
                modifiers: modifiers.into(),
                button,
            }),
            None,
        )
    };
    for button in [0x110, 0x111, 0x112] {
        assert!(check(mode(pointer("Alt+Ctrl", button))).is_ok());
    }
    assert_eq!(
        refused(pointer("Alt+Ctrl", 0x113)),
        InvalidOverview::Button(0x113)
    );
    assert!(matches!(
        refused(pointer(&past, 0x110)),
        InvalidOverview::Name { .. }
    ));
}

#[test]
fn the_templates_are_at_most_64() {
    let nodes = |n: usize| OverviewBody {
        nodes: vec![node(true); n],
        ..body()
    };
    assert!(check(mode(nodes(MAX_TEMPLATES))).is_ok());
    assert_eq!(
        refused(nodes(MAX_TEMPLATES + 1)),
        InvalidOverview::Templates(MAX_TEMPLATES + 1)
    );
}

#[test]
fn the_frame_program_is_required_and_within_the_caps() {
    assert_eq!(
        refused(OverviewBody {
            frame: None,
            ..body()
        }),
        InvalidOverview::NoFrame
    );
    let code = |bytes: usize| OverviewBody {
        frame: Some(IrProgram {
            code: vec![0; bytes],
            inputs: Vec::new(),
        }),
        ..body()
    };
    assert!(check(mode(code(MAX_PROGRAM_BYTES))).is_ok());
    assert_eq!(
        refused(code(MAX_PROGRAM_BYTES + 1)),
        InvalidOverview::ProgramTooLong {
            program: "frame",
            bytes: MAX_PROGRAM_BYTES + 1
        }
    );
    let inputs = |n: usize| OverviewBody {
        frame: Some(program(vec![IrSymbol::Overview(OverviewSymbol::Open); n])),
        ..body()
    };
    assert!(check(mode(inputs(MAX_PROGRAM_INPUTS))).is_ok());
    assert_eq!(
        refused(inputs(MAX_PROGRAM_INPUTS + 1)),
        InvalidOverview::ProgramInputs {
            program: "frame",
            count: MAX_PROGRAM_INPUTS + 1
        }
    );
}

#[test]
fn the_frame_program_reads_overview_symbols_driven_values_and_config_numbers_alone() {
    let reading = |symbol: IrSymbol| OverviewBody {
        frame: Some(program(vec![symbol])),
        ..body()
    };
    for symbol in OverviewSymbol::ALL {
        assert!(check(mode(reading(IrSymbol::Overview(symbol)))).is_ok());
    }
    for foreign in [
        IrSymbol::Start(EffectSymbol::RestLeft),
        IrSymbol::Simulation(SimulationSymbol::Dt),
        IrSymbol::Driven(0),
        IrSymbol::StartOutput(0),
    ] {
        assert_eq!(
            refused(reading(foreign.clone())),
            InvalidOverview::NotAnOverviewInput {
                program: "frame",
                symbol: foreign
            }
        );
    }
    // One mode value and one item value: places 0 and 1; 2 is past them.
    assert!(check(mode(reading(IrSymbol::OverviewValue(1)))).is_ok());
    assert_eq!(
        refused(reading(IrSymbol::OverviewValue(2))),
        InvalidOverview::NoSuchValue(2)
    );
    assert_eq!(
        refused(reading(IrSymbol::Config("effects.cube.nowhere".into()))),
        InvalidOverview::UnknownConfig("effects.cube.nowhere".into())
    );
    assert_eq!(
        refused(reading(IrSymbol::Config("effects.cube.opening".into()))),
        InvalidOverview::ConfigOfAnotherKind("effects.cube.opening".into())
    );
    assert!(matches!(
        refused(reading(IrSymbol::Config("k".repeat(MAX_NAME + 1)))),
        InvalidOverview::Name { .. }
    ));
}

#[test]
fn the_inputs_are_at_most_64_each_with_an_action_on_a_node_the_mode_has() {
    let key = |n: usize| OverviewInput {
        on: OverviewTrigger::Key(format!("{n}")),
        action: Some(OverviewAction::Number(1)),
    };
    let inputs = |n: usize| OverviewBody {
        inputs: (0..n).map(key).collect(),
        ..body()
    };
    assert!(check(mode(inputs(MAX_OVERVIEW_INPUTS))).is_ok());
    assert_eq!(
        refused(inputs(MAX_OVERVIEW_INPUTS + 1)),
        InvalidOverview::Inputs(MAX_OVERVIEW_INPUTS + 1)
    );
    let one = |on: OverviewTrigger, action: Option<OverviewAction>| OverviewBody {
        inputs: vec![OverviewInput { on, action }],
        ..body()
    };
    assert!(
        check(mode(one(
            OverviewTrigger::Click(1),
            Some(OverviewAction::Close)
        )))
        .is_ok()
    );
    assert_eq!(
        refused(one(OverviewTrigger::Click(2), Some(OverviewAction::Close))),
        InvalidOverview::NoSuchNode(2)
    );
    assert_eq!(
        refused(one(OverviewTrigger::Release, None)),
        InvalidOverview::NoAction(0)
    );
    assert!(matches!(
        refused(one(
            OverviewTrigger::Key("k".repeat(MAX_NAME + 1)),
            Some(OverviewAction::Close)
        )),
        InvalidOverview::Name { .. }
    ));
    for nowhere in [OverviewAction::Step(0), OverviewAction::Number(0)] {
        assert_eq!(
            refused(one(OverviewTrigger::Release, Some(nowhere))),
            InvalidOverview::Nowhere(nowhere)
        );
    }
    for fine in [
        OverviewAction::Step(-1),
        OverviewAction::Step(1),
        OverviewAction::Number(9),
    ] {
        assert!(check(mode(one(OverviewTrigger::Release, Some(fine)))).is_ok());
    }
}

#[test]
fn a_drag_s_numbers_are_finite_its_clamps_ordered_and_its_snap_has_a_motion() {
    let with = |drag: OverviewDrag| OverviewBody {
        drag: Some(drag),
        ..body()
    };
    assert_eq!(
        refused(with(OverviewDrag {
            scale_x: f32::NAN,
            ..drag()
        })),
        InvalidOverview::NotFinite("the drag's scale")
    );
    assert_eq!(
        refused(with(OverviewDrag {
            scale_y: Some(f32::INFINITY),
            ..drag()
        })),
        InvalidOverview::NotFinite("the drag's scale")
    );
    assert_eq!(
        refused(with(OverviewDrag {
            min_y: Some(1.0),
            max_y: Some(0.5),
            ..drag()
        })),
        InvalidOverview::Reversed("the drag's second axis")
    );
    assert!(
        check(mode(with(OverviewDrag {
            min_y: Some(0.5),
            max_y: Some(0.5),
            ..drag()
        })))
        .is_ok()
    );
    for snap in [0.0, -1.0] {
        assert_eq!(
            refused(with(OverviewDrag {
                snap_to: Some(OverviewSnap::Multiple(snap)),
                ..drag()
            })),
            InvalidOverview::NotAbove0("the drag's snap")
        );
    }
    assert_eq!(
        refused(with(OverviewDrag {
            snap_to: Some(OverviewSnap::Pages(OverviewPaging {
                period: f64::INFINITY,
                reversed: false,
            })),
            ..drag()
        })),
        InvalidOverview::NotFinite("the paging's period")
    );
    assert_eq!(
        refused(with(OverviewDrag {
            snap_to: Some(OverviewSnap::Pages(OverviewPaging {
                period: 0.0,
                reversed: false,
            })),
            ..drag()
        })),
        InvalidOverview::NotAbove0("the paging's period")
    );
    assert_eq!(
        refused(with(OverviewDrag {
            snap_animation: None,
            ..drag()
        })),
        InvalidOverview::NoSnapMotion
    );
    // Without a snap, the snap's motion is not read.
    assert!(
        check(mode(with(OverviewDrag {
            snap_to: None,
            snap_animation: None,
            snap_animation_from_config: None,
            on_release: None,
            ..drag()
        })))
        .is_ok()
    );
    assert_eq!(
        refused(with(OverviewDrag {
            scale_x_from_config: Some("effects.cube.background".into()),
            ..drag()
        })),
        InvalidOverview::ConfigOfAnotherKind("effects.cube.background".into())
    );
    assert_eq!(
        refused(with(OverviewDrag {
            snap_animation_from_config: Some("effects.cube.zoom".into()),
            ..drag()
        })),
        InvalidOverview::ConfigOfAnotherKind("effects.cube.zoom".into())
    );
}

#[test]
fn a_wheel_s_numbers_are_finite_and_ordered() {
    let with = |wheel: OverviewWheel| OverviewBody {
        wheel: Some(wheel),
        ..body()
    };
    let wheel = || OverviewWheel {
        step: 1.0,
        step_from_config: None,
        min: -2.0,
        max: 2.0,
    };
    assert!(check(mode(with(wheel()))).is_ok());
    assert_eq!(
        refused(with(OverviewWheel {
            step: f32::NAN,
            ..wheel()
        })),
        InvalidOverview::NotFinite("the wheel")
    );
    assert_eq!(
        refused(with(OverviewWheel {
            min: 3.0,
            ..wheel()
        })),
        InvalidOverview::Reversed("the wheel")
    );
    assert_eq!(
        refused(with(OverviewWheel {
            step_from_config: Some("effects.wobbly.enabled".into()),
            ..wheel()
        })),
        InvalidOverview::ConfigOfAnotherKind("effects.wobbly.enabled".into())
    );
}

#[test]
fn the_motions_are_the_ui_s_and_the_opening_one_is_required() {
    assert_eq!(
        refused(OverviewBody {
            open_animation: None,
            ..body()
        }),
        InvalidOverview::NoOpenMotion
    );
    let clamped = check(mode(OverviewBody {
        open_animation: Some(UiAnimation::Spring(UiSpring {
            response: 9.0,
            damping_fraction: 0.0,
        })),
        ..body()
    }))
    .expect("a spring past its range is clamped");
    assert_eq!(
        clamped.body.and_then(|b| b.open_animation),
        Some(UiAnimation::Spring(UiSpring {
            response: 5.0,
            damping_fraction: 0.1,
        }))
    );
    assert!(matches!(
        refused(OverviewBody {
            open_animation: Some(UiAnimation::Spring(UiSpring {
                response: f32::NAN,
                damping_fraction: 1.0,
            })),
            ..body()
        }),
        InvalidOverview::Animation(_)
    ));
    assert_eq!(
        refused(OverviewBody {
            background_from_config: Some("effects.cube.opening".into()),
            ..body()
        }),
        InvalidOverview::ConfigOfAnotherKind("effects.cube.opening".into())
    );
    assert_eq!(
        refused(OverviewBody {
            open_animation_from_config: Some("effects.cube.background".into()),
            ..body()
        }),
        InvalidOverview::ConfigOfAnotherKind("effects.cube.background".into())
    );
}

#[test]
fn the_driven_values_are_at_most_8_of_the_mode_and_4_of_an_item() {
    let target = || value(vec![IrSymbol::Overview(OverviewSymbol::Open)]);
    let values = |mode_values: usize, item_values: usize| OverviewBody {
        frame: Some(program(Vec::new())),
        mode_values: vec![target(); mode_values],
        item_values: vec![target(); item_values],
        ..body()
    };
    assert!(check(mode(values(MAX_MODE_VALUES, MAX_ITEM_VALUES))).is_ok());
    assert_eq!(
        refused(values(MAX_MODE_VALUES + 1, 0)),
        InvalidOverview::Values {
            which: "mode",
            count: MAX_MODE_VALUES + 1,
            cap: MAX_MODE_VALUES
        }
    );
    assert_eq!(
        refused(values(0, MAX_ITEM_VALUES + 1)),
        InvalidOverview::Values {
            which: "item",
            count: MAX_ITEM_VALUES + 1,
            cap: MAX_ITEM_VALUES
        }
    );
    let one = |v: OverviewValue| OverviewBody {
        frame: Some(program(Vec::new())),
        mode_values: vec![v],
        item_values: Vec::new(),
        ..body()
    };
    assert_eq!(
        refused(one(OverviewValue {
            target: None,
            ..target()
        })),
        InvalidOverview::IncompleteValue("target")
    );
    assert_eq!(
        refused(one(OverviewValue {
            animation: None,
            ..target()
        })),
        InvalidOverview::IncompleteValue("animation")
    );
    // A target reads overview symbols and config values, not the driven values.
    assert_eq!(
        refused(one(value(vec![IrSymbol::OverviewValue(0)]))),
        InvalidOverview::NotAnOverviewInput {
            program: "target",
            symbol: IrSymbol::OverviewValue(0)
        }
    );
    assert_eq!(
        refused(one(OverviewValue {
            target: Some(IrProgram {
                code: vec![0; MAX_PROGRAM_BYTES + 1],
                inputs: Vec::new(),
            }),
            ..target()
        })),
        InvalidOverview::ProgramTooLong {
            program: "target",
            bytes: MAX_PROGRAM_BYTES + 1
        }
    );
}

/// A refused mode is told as kind OVERVIEW, INVALID, at its place with its id.
#[test]
fn a_refused_mode_is_told_with_its_id() {
    let change = OverviewChange::Refused {
        index: 4,
        id: OverviewModeId(3),
        why: InvalidOverview::NoFrame,
    };
    let told = change.told().expect("told");
    assert_eq!(
        (told.kind, told.index, told.reason, told.declared_id),
        (
            DeclarationKind::Overview,
            4,
            Some(DeclarationRefusal::Invalid),
            Some(3)
        )
    );
    assert_eq!(told.detail, "no frame program");
    assert_eq!(OverviewChange::Reset.told(), None);
}

/// m7-stage4-freeze 1.4 (J-5555): every `*_from_config` path names a config value kokeWM knows,
/// of its field's kind, or the mode is INVALID; the snap's path too when the drag does not snap.
#[test]
fn a_snap_motion_s_config_path_is_checked_without_a_snap_too() {
    let without_snap = |path: &str| OverviewBody {
        drag: Some(OverviewDrag {
            snap_to: None,
            snap_animation: None,
            snap_animation_from_config: Some(path.into()),
            ..drag()
        }),
        ..body()
    };
    assert!(check(mode(without_snap("effects.cube.opening"))).is_ok());
    assert_eq!(
        refused(without_snap("effects.cube.nothing")),
        InvalidOverview::UnknownConfig("effects.cube.nothing".into())
    );
    assert_eq!(
        refused(without_snap("effects.cube.zoom")),
        InvalidOverview::ConfigOfAnotherKind("effects.cube.zoom".into())
    );
}

/// J-5392 (m7-stage4-freeze 1.4's "existing values only"): a declared mode asks a group switch
/// with EXPO or CUBE and an activation with OVERVIEW or SWITCHER; another of the stage-3 values
/// (a taskbar's, kokeWM's own, a client's) is INVALID.
#[test]
fn a_mode_asks_with_an_overview_s_cause_and_source_alone() {
    for cause in [GroupSwitchCause::Expo, GroupSwitchCause::Cube] {
        for source in [ActivationSource::Overview, ActivationSource::Switcher] {
            let body = OverviewBody {
                group_cause: cause,
                window_source: source,
                ..body()
            };
            assert!(check(mode(body)).is_ok(), "{cause:?} {source:?}");
        }
    }
    for cause in [GroupSwitchCause::ExtWorkspace, GroupSwitchCause::Builtin] {
        assert_eq!(
            refused(OverviewBody {
                group_cause: cause,
                ..body()
            }),
            InvalidOverview::GroupCause(cause)
        );
    }
    assert_eq!(
        refused(OverviewBody {
            window_source: ActivationSource::Client,
            ..body()
        }),
        InvalidOverview::WindowSource(ActivationSource::Client)
    );
}

// --- The send and the drop (version 5; m8-stage5-freeze 1.1, 1.2, 1.5). ---

mod send {
    use super::{InvalidOverview, body, check, mode, node, refused};
    use crate::contract::{
        OverviewAction, OverviewBody, OverviewInput, OverviewSend, OverviewSendTarget,
        OverviewSendWindow, OverviewSource, OverviewTrigger, OverviewView, SnapEdge,
    };

    fn send(
        window: Option<OverviewSendWindow>,
        to: Option<OverviewSendTarget>,
        follow: bool,
    ) -> OverviewAction {
        OverviewAction::SendWindow(OverviewSend { window, to, follow })
    }

    fn dragged() -> OverviewAction {
        send(
            Some(OverviewSendWindow::Dragged),
            Some(OverviewSendTarget::UnderPointer),
            false,
        )
    }

    fn input(on: OverviewTrigger, action: OverviewAction) -> OverviewInput {
        OverviewInput {
            on,
            action: Some(action),
        }
    }

    /// Expo's shape: the grid of groups, a `for_each` GROUP template at 0, no drag, its drop.
    fn expo() -> OverviewBody {
        OverviewBody {
            drag: None,
            inputs: vec![
                input(OverviewTrigger::Click(0), OverviewAction::ShowUnderPointer),
                input(OverviewTrigger::Drop(0), dragged()),
            ],
            ..body()
        }
    }

    /// A switcher's shape: the output's windows, no drag.
    fn switcher(inputs: Vec<OverviewInput>) -> OverviewBody {
        OverviewBody {
            source: OverviewSource::OutputWindows,
            drag: None,
            inputs,
            ..body()
        }
    }

    /// m8-stage5-freeze 1.1, 1.5: expo's drop is taken, its send following too, and with keys
    /// that send the window under the pointer to a number or a direction; the mode is kept as
    /// it came (kokeWM's app applies the sends: m8-plan 3.3).
    #[test]
    fn expo_s_drop_and_keys_that_send_are_taken() {
        let mut taken = expo();
        taken.inputs.push(input(
            OverviewTrigger::Drop(0),
            send(
                Some(OverviewSendWindow::Dragged),
                Some(OverviewSendTarget::UnderPointer),
                true,
            ),
        ));
        taken.inputs.remove(1);
        for (key, to) in [
            ("Shift+1", OverviewSendTarget::Number(1)),
            ("Shift+F12", OverviewSendTarget::Number(64)),
            ("Shift+Left", OverviewSendTarget::Direction(SnapEdge::Left)),
            ("Shift+Return", OverviewSendTarget::Chosen),
            ("Shift+space", OverviewSendTarget::UnderPointer),
        ] {
            taken.inputs.push(input(
                OverviewTrigger::Key(key.into()),
                send(Some(OverviewSendWindow::UnderPointer), Some(to), false),
            ));
        }
        let declared = mode(taken);
        assert_eq!(check(declared.clone()), Ok(declared.clone()));
        let row = mode(OverviewBody {
            source: OverviewSource::GroupRow,
            inputs: vec![input(
                OverviewTrigger::Key("Shift+1".into()),
                send(
                    Some(OverviewSendWindow::UnderPointer),
                    Some(OverviewSendTarget::Number(2)),
                    false,
                ),
            )],
            ..expo()
        });
        assert_eq!(check(row.clone()), Ok(row));
        let windows = mode(switcher(vec![input(
            OverviewTrigger::Key("Shift+1".into()),
            send(
                Some(OverviewSendWindow::Chosen),
                Some(OverviewSendTarget::Number(1)),
                true,
            ),
        )]));
        assert_eq!(check(windows.clone()), Ok(windows));
    }

    /// m8-stage5-freeze 1.5: a drop is a `for_each` GROUP template's place in a mode of the
    /// grid of groups, at most one, in a mode without a drag, of the send of the window it
    /// lifted to the item under the pointer; each broken alone refuses the mode.
    #[test]
    fn a_drop_breaks_none_of_its_rules() {
        let drop_detail = |body: OverviewBody| match refused(body) {
            InvalidOverview::Drop(detail) => detail,
            other => panic!("{other:?}"),
        };
        let mut window_view = expo();
        window_view.nodes[0].view = OverviewView::Window;
        assert!(drop_detail(window_view).contains("GROUP"));
        let mut not_each = expo();
        not_each.nodes[0] = node(false);
        assert!(drop_detail(not_each).contains("for_each"));
        assert!(
            drop_detail(OverviewBody {
                source: OverviewSource::GroupRow,
                ..expo()
            })
            .contains("GROUP_GRID")
        );
        let mut twice = expo();
        twice
            .inputs
            .push(input(OverviewTrigger::Drop(0), dragged()));
        assert!(drop_detail(twice).contains("second"));
        assert!(
            drop_detail(OverviewBody {
                drag: body().drag,
                ..expo()
            })
            .contains("drag")
        );
        for action in [
            OverviewAction::ShowUnderPointer,
            send(
                Some(OverviewSendWindow::UnderPointer),
                Some(OverviewSendTarget::UnderPointer),
                false,
            ),
            send(
                Some(OverviewSendWindow::Dragged),
                Some(OverviewSendTarget::Number(1)),
                false,
            ),
        ] {
            let mut other = expo();
            other.inputs[1].action = Some(action);
            assert!(drop_detail(other).contains("action"), "{action:?}");
        }
        let mut past = expo();
        past.inputs[1].on = OverviewTrigger::Drop(2);
        assert_eq!(refused(past), InvalidOverview::NoSuchNode(2));
    }

    /// m8-stage5-freeze 1.2, 1.5: a send names its window and its group; the lifted window is
    /// a drop's alone, the pointer's a group source's mode's, the chosen window a window
    /// source's and the chosen group a group source's; a number is 1 to 64; and a drag's
    /// release does not send. Each broken alone refuses the mode.
    #[test]
    fn a_send_breaks_none_of_its_rules() {
        let send_detail = |body: OverviewBody| match refused(body) {
            InvalidOverview::Send(detail) => detail,
            other => panic!("{other:?}"),
        };
        let key = |action| input(OverviewTrigger::Key("Shift+1".into()), action);
        let in_expo = |action| OverviewBody {
            inputs: vec![key(action)],
            ..expo()
        };
        let to_one = Some(OverviewSendTarget::Number(1));
        assert!(send_detail(in_expo(send(None, to_one, false))).contains("window"));
        assert!(
            send_detail(in_expo(send(
                Some(OverviewSendWindow::UnderPointer),
                None,
                false
            )))
            .contains("group")
        );
        assert!(
            send_detail(in_expo(send(
                Some(OverviewSendWindow::Dragged),
                to_one,
                false
            )))
            .contains("drop")
        );
        for number in [0, 65, u32::MAX] {
            assert!(
                send_detail(in_expo(send(
                    Some(OverviewSendWindow::UnderPointer),
                    Some(OverviewSendTarget::Number(number)),
                    false,
                )))
                .contains("64"),
                "{number}"
            );
        }
        assert!(
            send_detail(in_expo(send(
                Some(OverviewSendWindow::Chosen),
                to_one,
                false
            )))
            .contains("window source")
        );
        for (window, to) in [
            (
                OverviewSendWindow::UnderPointer,
                OverviewSendTarget::Number(1),
            ),
            (OverviewSendWindow::Chosen, OverviewSendTarget::UnderPointer),
            (OverviewSendWindow::Chosen, OverviewSendTarget::Chosen),
        ] {
            assert!(
                send_detail(switcher(vec![key(send(Some(window), Some(to), false))]))
                    .contains("group source"),
                "{window:?} {to:?}"
            );
        }
        let mut released = body();
        if let Some(drag) = released.drag.as_mut() {
            drag.on_release = Some(send(
                Some(OverviewSendWindow::UnderPointer),
                Some(OverviewSendTarget::Number(1)),
                false,
            ));
        }
        assert!(send_detail(released).contains("drag"));
    }

    /// m8-stage5-freeze 2: a mode with a drop or a send is of version 5 (a session of version
    /// 4 refuses it whole, `NotInVersion`); without, of version 4; a forget of version 4.
    #[test]
    fn a_drop_or_a_send_makes_a_mode_of_version_5() {
        use crate::check::{self, Rejected};
        use crate::contract::{Command, DeclareOverview, OverviewModeId};
        let command = |body: Option<OverviewBody>| {
            Command::DeclareOverview(Box::new(DeclareOverview {
                id: OverviewModeId(1),
                body,
                default_package: true,
                revision: 1,
            }))
        };
        let mut key_sends = body();
        key_sends.inputs.push(input(
            OverviewTrigger::Key("Shift+1".into()),
            send(
                Some(OverviewSendWindow::UnderPointer),
                Some(OverviewSendTarget::Number(1)),
                false,
            ),
        ));
        let mut drop_alone = expo();
        drop_alone.inputs[1].action = Some(OverviewAction::Close);
        let mut release_sends = body();
        if let Some(drag) = release_sends.drag.as_mut() {
            drag.on_release = Some(dragged());
        }
        for (what, body) in [
            ("expo's drop and send", expo()),
            ("a key's send", key_sends),
            ("a drop alone", drop_alone),
            ("a drag's release's send", release_sends),
        ] {
            let declared = command(Some(body));
            assert_eq!(declared.version(), 5, "{what}");
            assert_eq!(
                check::version(&declared, 4),
                Err(Rejected::NotInVersion {
                    needs: 5,
                    chosen: 4
                }),
                "{what}"
            );
        }
        assert_eq!(command(Some(body())).version(), 4);
        assert_eq!(command(None).version(), 4);
    }
}
