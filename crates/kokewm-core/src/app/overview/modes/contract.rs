// SPDX-License-Identifier: GPL-3.0-or-later
//! The contract's overview mode in the scene model's terms (m7-stage4-freeze 1.4): koke-policy
//! took the shape ([`koke_policy::overview::check`]); this maps the body onto
//! [`ModeParts`] and has [`DeclaredMode::check`] check its programs and costs. Either's refusal
//! is the declaration's ([`Refusal`]: the app tells it as OVERVIEW, INVALID, its id).
//!
//! Version 5's drops and sends map to the mode's inputs ([`On::Drop`], [`Action::Send`]: m8-plan
//! 3.3, W-O); a send as a drag's release, which koke-policy refuses, has no place.

use koke_policy::contract::{
    ActivationSource, DeclareOverview, EffectPrecision, GroupSwitchCause, IrProgram, IrSymbol,
    OverviewAction, OverviewBody, OverviewClosing, OverviewDrag, OverviewInput, OverviewNode,
    OverviewSend, OverviewSendTarget, OverviewSendWindow, OverviewSnap, OverviewSource,
    OverviewSymbol, OverviewTrigger, OverviewValue, OverviewView, OverviewWheel, SnapEdge,
};
use koke_ui::animate::Precision;
use koke_ui::{Animation, Stage};

use super::super::Picked;
use super::super::declared::check::{DeclaredMode, ModeError};
use super::super::declared::mode::{
    Action, Closing, Configured, Direction, Drag, GroupCause, Input, ModeInput, ModeParts, On,
    Paging, ProgramParts, Properties, Send, SendTo, SendWindow, SnapTo, Source, Symbol, Template,
    ValueParts, View, Wheel,
};
use crate::app::policy::declarations::overviews::OverviewCheck;
use crate::app::ui::convert::animation;

/// What of a body the scene model has no place for (koke-policy refuses each of these first:
/// kept so that a tier read back is never trusted).
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub(crate) enum Unmapped {
    #[error("no body")]
    NoBody,
    #[error("no {0}")]
    Missing(&'static str),
    #[error("the {program} program reads {symbol}, which no overview program reads")]
    Input {
        program: &'static str,
        symbol: String,
    },
    #[error("the group cause {0:?}, not EXPO or CUBE")]
    Cause(GroupSwitchCause),
    #[error("the window source {0:?}, not OVERVIEW or SWITCHER")]
    WindowSource(ActivationSource),
    #[error("a drag's release sends a window")]
    ReleaseSends,
}

/// Why kokeWM does not take a declared mode past its shape.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub(crate) enum Refusal {
    #[error(transparent)]
    Unmapped(#[from] Unmapped),
    #[error(transparent)]
    Mode(#[from] ModeError),
}

/// `declare` checked as kokeWM's revision `revision` of its id: mapped ([`parts`]), then its
/// programs and costs ([`DeclaredMode::check`]).
pub(crate) fn checked(declare: &DeclareOverview, revision: u64) -> Result<DeclaredMode, Refusal> {
    let body = declare.body.as_ref().ok_or(Unmapped::NoBody)?;
    Ok(DeclaredMode::check(declare.id.0, revision, parts(body)?)?)
}

/// The check kokeWM holds a declared mode to (the policy's batches, those held while it is
/// handed over and the copy's tiers): [`checked`].
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct SceneChecks;

impl OverviewCheck for SceneChecks {
    fn check(&self, declare: &DeclareOverview) -> Result<(), String> {
        checked(declare, 1).map(drop).map_err(|e| e.to_string())
    }
}

/// `body` in the scene model's terms.
pub(crate) fn parts(body: &OverviewBody) -> Result<ModeParts, Unmapped> {
    let frame = body
        .frame
        .as_ref()
        .ok_or(Unmapped::Missing("frame program"))?;
    let open = body
        .open_animation
        .as_ref()
        .ok_or(Unmapped::Missing("opening motion"))?;
    Ok(ModeParts {
        properties: Properties {
            source: source(body.source),
            closing: match body.closing {
                OverviewClosing::AtOnce => Closing::AtOnce,
                OverviewClosing::AfterMotion => Closing::AfterMotion,
                OverviewClosing::AfterMotionAndAnswer => Closing::AfterMotionAndAnswer,
            },
            holds_modifiers: body.holds_modifiers,
            shows_group_switch: body.shows_group_switch,
            group_cause: match body.group_cause {
                GroupSwitchCause::Expo => GroupCause::Expo,
                GroupSwitchCause::Cube => GroupCause::Cube,
                other => return Err(Unmapped::Cause(other)),
            },
            window_source: match body.window_source {
                ActivationSource::Overview => Picked::Overview,
                ActivationSource::Switcher => Picked::Switcher,
                other => return Err(Unmapped::WindowSource(other)),
            },
        },
        background: Configured {
            value: body.background,
            from_config: body.background_from_config.clone(),
        },
        templates: body.nodes.iter().map(template).collect(),
        frame: program("frame", frame)?,
        inputs: body.inputs.iter().map(input).collect::<Result<_, _>>()?,
        drag: body.drag.as_ref().map(drag).transpose()?,
        wheel: body.wheel.as_ref().map(wheel),
        open_animation: Configured {
            value: animation(open),
            from_config: body.open_animation_from_config.clone(),
        },
        mode_values: values(&body.mode_values)?,
        item_values: values(&body.item_values)?,
        pointer_chooses: body.pointer_chooses,
    })
}

fn source(source: OverviewSource) -> Source {
    match source {
        OverviewSource::GroupGrid => Source::GroupGrid,
        OverviewSource::GroupRow => Source::GroupRow,
        OverviewSource::OutputWindows => Source::OutputWindows,
        OverviewSource::ShownOutputWindows => Source::ShownOutputWindows,
    }
}

fn template(node: &OverviewNode) -> Template {
    let place = |at: u32| at as usize;
    Template {
        view: match node.view {
            OverviewView::Group => View::Group,
            OverviewView::Window => View::Window,
            OverviewView::WindowsInPlace => View::WindowsInPlace,
        },
        for_each: node.for_each,
        transform: place(node.transform),
        tint: node.tint.map(place),
        depth: node.depth.map(place),
        panels: node.panels,
    }
}

/// The scene model's symbol of the contract's (both in the freeze's order).
pub(crate) fn symbol(symbol: OverviewSymbol) -> Symbol {
    use OverviewSymbol as W;
    match symbol {
        W::Open => Symbol::Open,
        W::Index => Symbol::Index,
        W::Count => Symbol::Count,
        W::Choice => Symbol::Choice,
        W::ChoiceMotion => Symbol::ChoiceMotion,
        W::DragX => Symbol::DragX,
        W::DragY => Symbol::DragY,
        W::Wheel => Symbol::Wheel,
        W::OutputWidth => Symbol::OutputWidth,
        W::OutputHeight => Symbol::OutputHeight,
        W::ItemLeft => Symbol::ItemLeft,
        W::ItemTop => Symbol::ItemTop,
        W::ItemRight => Symbol::ItemRight,
        W::ItemBottom => Symbol::ItemBottom,
        W::Rows => Symbol::Rows,
        W::Columns => Symbol::Columns,
    }
}

/// `program`'s parts: its inputs the overview's symbols, its driven values and config numbers.
fn program(name: &'static str, program: &IrProgram) -> Result<ProgramParts, Unmapped> {
    let inputs = (program.inputs.iter())
        .map(|input| match input {
            IrSymbol::Overview(s) => Ok(Input::Symbol(symbol(*s))),
            IrSymbol::OverviewValue(v) => Ok(Input::Value(*v as usize)),
            IrSymbol::Config(path) => Ok(Input::Config(path.clone())),
            other => Err(Unmapped::Input {
                program: name,
                symbol: format!("{other:?}"),
            }),
        })
        .collect::<Result<_, _>>()?;
    Ok(ProgramParts {
        code: program.code.clone(),
        inputs,
    })
}

fn values(values: &[OverviewValue]) -> Result<Vec<ValueParts>, Unmapped> {
    values
        .iter()
        .map(|value| {
            let target = value.target.as_ref().ok_or(Unmapped::Missing("target"))?;
            let motion = value
                .animation
                .as_ref()
                .ok_or(Unmapped::Missing("motion"))?;
            Ok(ValueParts {
                target: program("target", target)?,
                animation: animation(motion),
                precision: match value.precision {
                    EffectPrecision::Px => Precision::Px,
                    EffectPrecision::Fraction => Precision::Fraction,
                    EffectPrecision::Degrees => Precision::Degrees,
                    EffectPrecision::Scale => Precision::Scale,
                },
            })
        })
        .collect()
}

/// `action` of an input (a key's, a click's, a release's or a drop's).
fn action(action: OverviewAction) -> Result<Action, Unmapped> {
    Ok(match action {
        OverviewAction::ShowGroup => Action::ShowGroup,
        OverviewAction::ShowWindow => Action::ShowWindow,
        OverviewAction::Step(step) => Action::Step(step),
        OverviewAction::Number(n) => Action::Number(n),
        OverviewAction::Direction(edge) => Action::Direction(direction(edge)),
        OverviewAction::Close => Action::Close,
        OverviewAction::Custom(n) => Action::Custom(n),
        OverviewAction::ShowUnderPointer => Action::ShowUnderPointer,
        OverviewAction::SendWindow(send) => Action::Send(self::send(send)?),
    })
}

/// `action` of a drag's release: a send has no place there.
fn release_action(action: OverviewAction) -> Result<Action, Unmapped> {
    match action {
        OverviewAction::SendWindow(_) => Err(Unmapped::ReleaseSends),
        action => self::action(action),
    }
}

fn direction(edge: SnapEdge) -> Direction {
    match edge {
        SnapEdge::Left => Direction::Left,
        SnapEdge::Right => Direction::Right,
        SnapEdge::Top => Direction::Up,
        SnapEdge::Bottom => Direction::Down,
        SnapEdge::TopLeft => Direction::UpLeft,
        SnapEdge::TopRight => Direction::UpRight,
        SnapEdge::BottomLeft => Direction::DownLeft,
        SnapEdge::BottomRight => Direction::DownRight,
    }
}

fn send(send: OverviewSend) -> Result<Send, Unmapped> {
    let window = match send.window.ok_or(Unmapped::Missing("send's window"))? {
        OverviewSendWindow::Dragged => SendWindow::Dragged,
        OverviewSendWindow::UnderPointer => SendWindow::UnderPointer,
        OverviewSendWindow::Chosen => SendWindow::Chosen,
    };
    let to = match send.to.ok_or(Unmapped::Missing("send's group"))? {
        OverviewSendTarget::UnderPointer => SendTo::UnderPointer,
        OverviewSendTarget::Chosen => SendTo::Chosen,
        OverviewSendTarget::Number(n) => SendTo::Number(n),
        OverviewSendTarget::Direction(edge) => SendTo::Direction(direction(edge)),
    };
    Ok(Send {
        window,
        to,
        follow: send.follow,
    })
}

/// `input` in the scene model's terms.
fn input(input: &OverviewInput) -> Result<ModeInput, Unmapped> {
    let on = match &input.on {
        OverviewTrigger::Key(key) => On::Key(key.clone()),
        OverviewTrigger::Click(place) => On::Click(*place as usize),
        OverviewTrigger::Release => On::Release,
        OverviewTrigger::Drop(place) => On::Drop(*place as usize),
    };
    let action = input.action.ok_or(Unmapped::Missing("input's action"))?;
    Ok(ModeInput {
        on,
        action: self::action(action)?,
    })
}

fn drag(drag: &OverviewDrag) -> Result<Drag, Unmapped> {
    let edge_y = (drag.min_y.is_some() || drag.max_y.is_some()).then(|| Stage::Clamp {
        min: drag.min_y.unwrap_or(f32::NEG_INFINITY),
        max: drag.max_y.unwrap_or(f32::INFINITY),
    });
    let snap = match drag.snap_to {
        None => SnapTo::Nowhere,
        Some(OverviewSnap::Multiple(m)) => SnapTo::Multiple(f64::from(m)),
        Some(OverviewSnap::Pages(pages)) => SnapTo::Pages(Paging {
            period: pages.period,
            reversed: pages.reversed,
        }),
    };
    Ok(Drag {
        scale_x: Configured {
            value: f64::from(drag.scale_x),
            from_config: drag.scale_x_from_config.clone(),
        },
        // No second scale: the second axis goes as the first, its config path too.
        scale_y: match drag.scale_y {
            Some(scale) => Configured {
                value: f64::from(scale),
                from_config: drag.scale_y_from_config.clone(),
            },
            None => Configured {
                value: f64::from(drag.scale_x),
                from_config: (drag.scale_y_from_config.clone())
                    .or_else(|| drag.scale_x_from_config.clone()),
            },
        },
        edge_y,
        snap,
        snap_animation: Configured {
            value: drag
                .snap_animation
                .as_ref()
                .map_or(Animation::None, animation),
            from_config: drag.snap_animation_from_config.clone(),
        },
        on_release: drag.on_release.map(release_action).transpose()?,
    })
}

fn wheel(wheel: &OverviewWheel) -> Wheel {
    Wheel {
        step: Configured {
            value: f64::from(wheel.step),
            from_config: wheel.step_from_config.clone(),
        },
        min: f64::from(wheel.min),
        max: f64::from(wheel.max),
    }
}
