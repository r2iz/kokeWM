// SPDX-License-Identifier: GPL-3.0-or-later
//! Strategies for version 4's overview modes, their Custom actions and the answers, of any
//! shape (the wire carries what koke-policy's check would refuse), with version 5's sends and
//! drops.

use koke_policy::contract::{
    ActivationSource, BindingFlags, DeclareOverview, EffectPrecision, GroupSwitchCause, IrProgram,
    IrSymbol, OverviewAction, OverviewBody, OverviewClosing, OverviewCommand, OverviewCommandKind,
    OverviewCustom, OverviewDrag, OverviewEntry, OverviewInput, OverviewModeId, OverviewNode,
    OverviewOpener, OverviewPaging, OverviewPointerEntry, OverviewSend, OverviewSendTarget,
    OverviewSendWindow, OverviewSnap, OverviewSource, OverviewSymbol, OverviewTrigger,
    OverviewValue, OverviewView, OverviewWheel, SnapEdge,
};
use proptest::collection::vec;
use proptest::option;
use proptest::prelude::*;
use proptest::sample::select;

use super::{group_id, output_id, text, ui, window_id};

pub fn mode_id() -> impl Strategy<Value = OverviewModeId> {
    any::<u32>().prop_map(OverviewModeId)
}

pub fn overview_symbol() -> impl Strategy<Value = OverviewSymbol> {
    select(OverviewSymbol::ALL.to_vec())
}

fn program() -> impl Strategy<Value = IrProgram> {
    let symbol = prop_oneof![
        overview_symbol().prop_map(IrSymbol::Overview),
        any::<u32>().prop_map(IrSymbol::OverviewValue),
        text().prop_map(IrSymbol::Config),
    ];
    (vec(any::<u8>(), 0..16), vec(symbol, 0..4))
        .prop_map(|(code, inputs)| IrProgram { code, inputs })
}

fn node() -> impl Strategy<Value = OverviewNode> {
    use OverviewView::*;
    (
        select(vec![Group, Window, WindowsInPlace]),
        any::<(bool, u32, bool)>(),
        option::of(any::<u32>()),
        option::of(any::<u32>()),
    )
        .prop_map(
            |(view, (for_each, transform, panels), tint, depth)| OverviewNode {
                view,
                for_each,
                transform,
                tint,
                panels,
                depth,
            },
        )
}

fn value() -> impl Strategy<Value = OverviewValue> {
    use EffectPrecision::*;
    (
        option::of(program()),
        option::of(ui::animation()),
        select(vec![Px, Fraction, Degrees, Scale]),
    )
        .prop_map(|(target, animation, precision)| OverviewValue {
            target,
            animation,
            precision,
        })
}

fn edge() -> impl Strategy<Value = SnapEdge> {
    use SnapEdge::*;
    select(vec![
        Top,
        Bottom,
        Left,
        Right,
        TopLeft,
        TopRight,
        BottomLeft,
        BottomRight,
    ])
}

fn send() -> impl Strategy<Value = OverviewSend> {
    let window = select(vec![
        OverviewSendWindow::Dragged,
        OverviewSendWindow::UnderPointer,
        OverviewSendWindow::Chosen,
    ]);
    let to = prop_oneof![
        Just(OverviewSendTarget::UnderPointer),
        Just(OverviewSendTarget::Chosen),
        any::<u32>().prop_map(OverviewSendTarget::Number),
        edge().prop_map(OverviewSendTarget::Direction),
    ];
    (option::of(window), option::of(to), any::<bool>())
        .prop_map(|(window, to, follow)| OverviewSend { window, to, follow })
}

fn action() -> impl Strategy<Value = OverviewAction> {
    prop_oneof![
        Just(OverviewAction::ShowGroup),
        Just(OverviewAction::ShowWindow),
        any::<i32>().prop_map(OverviewAction::Step),
        any::<u32>().prop_map(OverviewAction::Number),
        edge().prop_map(OverviewAction::Direction),
        Just(OverviewAction::Close),
        any::<u32>().prop_map(OverviewAction::Custom),
        Just(OverviewAction::ShowUnderPointer),
        send().prop_map(OverviewAction::SendWindow),
    ]
}

fn input() -> impl Strategy<Value = OverviewInput> {
    let on = prop_oneof![
        text().prop_map(OverviewTrigger::Key),
        any::<u32>().prop_map(OverviewTrigger::Click),
        Just(OverviewTrigger::Release),
        any::<u32>().prop_map(OverviewTrigger::Drop),
    ];
    (on, option::of(action())).prop_map(|(on, action)| OverviewInput { on, action })
}

/// A config path, or none (the wire's empty string).
fn path() -> impl Strategy<Value = Option<String>> {
    option::of(text().prop_filter("a path is not empty", |t| !t.is_empty()))
}

fn number() -> impl Strategy<Value = f32> {
    prop_oneof![Just(0.0f32), -1e3f32..1e3]
}

fn drag() -> impl Strategy<Value = OverviewDrag> {
    let snap = option::of(prop_oneof![
        number().prop_map(OverviewSnap::Multiple),
        (-10.0..10.0f64, any::<bool>()).prop_map(|(period, reversed)| OverviewSnap::Pages(
            OverviewPaging { period, reversed }
        )),
    ]);
    (
        (number(), option::of(number()), path(), path()),
        (option::of(number()), option::of(number()), snap),
        (option::of(ui::animation()), path(), option::of(action())),
    )
        .prop_map(
            |(
                (scale_x, scale_y, scale_x_from_config, scale_y_from_config),
                (min_y, max_y, snap_to),
                (snap_animation, snap_animation_from_config, on_release),
            )| OverviewDrag {
                scale_x,
                scale_y,
                scale_x_from_config,
                scale_y_from_config,
                min_y,
                max_y,
                snap_to,
                snap_animation,
                snap_animation_from_config,
                on_release,
            },
        )
}

fn wheel() -> impl Strategy<Value = OverviewWheel> {
    (number(), path(), number(), number()).prop_map(|(step, step_from_config, min, max)| {
        OverviewWheel {
            step,
            step_from_config,
            min,
            max,
        }
    })
}

fn entry() -> impl Strategy<Value = OverviewEntry> {
    let kind = prop_oneof![
        text().prop_map(OverviewOpener::Key),
        (text(), any::<u32>()).prop_map(|(modifiers, button)| OverviewOpener::Pointer(
            OverviewPointerEntry { modifiers, button }
        )),
    ];
    let flags = any::<(bool, bool, bool)>().prop_map(|(repeat, when_locked, when_inhibited)| {
        BindingFlags {
            repeat,
            when_locked,
            when_inhibited,
        }
    });
    (kind, flags, path()).prop_map(|(kind, flags, config_action)| OverviewEntry {
        kind,
        flags,
        config_action,
    })
}

fn body() -> impl Strategy<Value = OverviewBody> {
    use OverviewClosing::*;
    use OverviewSource::*;
    let shape = (
        option::of(entry()),
        select(vec![GroupGrid, GroupRow, OutputWindows, ShownOutputWindows]),
        select(vec![AtOnce, AfterMotion, AfterMotionAndAnswer]),
        any::<(bool, bool, u32, bool)>(),
        select(vec![
            GroupSwitchCause::Expo,
            GroupSwitchCause::Cube,
            GroupSwitchCause::ExtWorkspace,
            GroupSwitchCause::Builtin,
        ]),
        select(vec![
            ActivationSource::Client,
            ActivationSource::Overview,
            ActivationSource::Switcher,
        ]),
    );
    let scene = (
        vec(node(), 0..3),
        option::of(program()),
        vec(input(), 0..3),
        option::of(drag()),
        option::of(wheel()),
        option::of(ui::animation()),
    );
    let values = (vec(value(), 0..2), vec(value(), 0..2), path(), path());
    (shape, scene, values).prop_map(
        |(
            (
                entry,
                source,
                closing,
                (holds_modifiers, shows_group_switch, background, pointer_chooses),
                group_cause,
                window_source,
            ),
            (nodes, frame, inputs, drag, wheel, open_animation),
            (mode_values, item_values, background_from_config, open_animation_from_config),
        )| OverviewBody {
            entry,
            source,
            closing,
            holds_modifiers,
            shows_group_switch,
            group_cause,
            window_source,
            background,
            nodes,
            frame,
            inputs,
            drag,
            wheel,
            open_animation,
            mode_values,
            item_values,
            background_from_config,
            open_animation_from_config,
            pointer_chooses,
        },
    )
}

pub fn declare() -> BoxedStrategy<DeclareOverview> {
    (mode_id(), option::of(body()), any::<(bool, u32)>())
        .prop_map(|(id, body, (default_package, revision))| DeclareOverview {
            id,
            body,
            default_package,
            revision,
        })
        .boxed()
}

pub fn command() -> impl Strategy<Value = OverviewCommand> {
    (
        mode_id(),
        select(vec![
            OverviewCommandKind::Close,
            OverviewCommandKind::Choose,
        ]),
        any::<(u32, u32)>(),
    )
        .prop_map(|(mode, kind, (instance, request))| OverviewCommand {
            mode,
            kind,
            instance,
            request,
        })
}

pub fn custom() -> impl Strategy<Value = OverviewCustom> {
    (
        (mode_id(), any::<u32>(), output_id()),
        (option::of(window_id()), option::of(group_id())),
        any::<(u32, u32, u32)>(),
    )
        .prop_map(
            |((mode, action, output), (window, group), (revision, instance, request))| {
                OverviewCustom {
                    mode,
                    action,
                    window,
                    group,
                    output,
                    revision,
                    instance,
                    request,
                }
            },
        )
}
