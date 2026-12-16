// SPDX-License-Identifier: GPL-3.0-or-later
//! Version 4's overview modes, their Custom actions and the answers, to their prost messages
//! and back. A oneof the contract requires (an action's kind, an input's `on`, an entry's
//! kind, an answer's kind) and the mode's id are wire errors when absent; a message field of a
//! body is the shape check's ([`crate::overview`]).

use super::declarations::snap_edge;
use super::effect::effect_precision;
use super::{WireError, activation_source, each, group_switch_cause, pb, required};
use crate::contract::ui::UiAnimation;
use crate::contract::{
    DeclareOverview, IrProgram, OverviewAction, OverviewBody, OverviewClosing, OverviewCommand,
    OverviewCommandKind, OverviewCustom, OverviewDrag, OverviewEntry, OverviewInput,
    OverviewModeId, OverviewNode, OverviewOpener, OverviewPaging, OverviewPointerEntry,
    OverviewSend, OverviewSendTarget, OverviewSendWindow, OverviewSnap, OverviewSource,
    OverviewSymbol, OverviewTrigger, OverviewValue, OverviewView, OverviewWheel,
};
use pb::{
    overview_action, overview_command, overview_drag, overview_entry, overview_input, overview_send,
};

wire_enum!(pub(super) overview_symbol: OverviewSymbol <-> OverviewSymbol {
    Open, Index, Count, Choice, ChoiceMotion, DragX, DragY, Wheel, OutputWidth, OutputHeight,
    ItemLeft, ItemTop, ItemRight, ItemBottom, Rows, Columns
});
wire_enum!(overview_source: OverviewSource <-> OverviewSource {
    GroupGrid, GroupRow, OutputWindows, ShownOutputWindows
});
wire_enum!(overview_closing: OverviewClosing <-> OverviewClosing {
    AtOnce, AfterMotion, AfterMotionAndAnswer
});
wire_enum!(overview_view: OverviewView <-> OverviewView { Group, Window, WindowsInPlace });

/// A config path: the wire's empty string is none.
fn path(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

fn animation(animation: Option<pb::UiAnimation>) -> Result<Option<UiAnimation>, WireError> {
    animation.map(UiAnimation::try_from).transpose()
}

fn program(program: Option<pb::IrProgram>) -> Result<Option<IrProgram>, WireError> {
    program.map(IrProgram::try_from).transpose()
}

impl From<OverviewModeId> for pb::OverviewModeId {
    fn from(OverviewModeId(value): OverviewModeId) -> Self {
        Self { value }
    }
}

impl From<pb::OverviewModeId> for OverviewModeId {
    fn from(pb::OverviewModeId { value }: pb::OverviewModeId) -> Self {
        Self(value)
    }
}

impl From<OverviewNode> for pb::OverviewNode {
    fn from(
        OverviewNode {
            view,
            for_each,
            transform,
            tint,
            panels,
            depth,
        }: OverviewNode,
    ) -> Self {
        Self {
            view: pb::OverviewView::from(view) as i32,
            for_each,
            transform,
            tint,
            panels,
            depth,
        }
    }
}

impl TryFrom<pb::OverviewNode> for OverviewNode {
    type Error = WireError;

    fn try_from(
        pb::OverviewNode {
            view,
            for_each,
            transform,
            tint,
            panels,
            depth,
        }: pb::OverviewNode,
    ) -> Result<Self, WireError> {
        Ok(Self {
            view: overview_view(view, "OverviewNode.view")?,
            for_each,
            transform,
            tint,
            panels,
            depth,
        })
    }
}

impl From<OverviewValue> for pb::OverviewValue {
    fn from(
        OverviewValue {
            target,
            animation,
            precision,
        }: OverviewValue,
    ) -> Self {
        Self {
            target: target.map(Into::into),
            animation: animation.map(Into::into),
            precision: pb::EffectPrecision::from(precision) as i32,
        }
    }
}

impl TryFrom<pb::OverviewValue> for OverviewValue {
    type Error = WireError;

    fn try_from(
        pb::OverviewValue {
            target,
            animation: motion,
            precision,
        }: pb::OverviewValue,
    ) -> Result<Self, WireError> {
        Ok(Self {
            target: program(target)?,
            animation: animation(motion)?,
            precision: effect_precision(precision, "OverviewValue.precision")?,
        })
    }
}

impl From<OverviewAction> for pb::OverviewAction {
    fn from(action: OverviewAction) -> Self {
        use overview_action::Kind;
        let kind = match action {
            OverviewAction::ShowGroup => Kind::ShowGroup(pb::Empty {}),
            OverviewAction::ShowWindow => Kind::ShowWindow(pb::Empty {}),
            OverviewAction::Step(by) => Kind::Step(by),
            OverviewAction::Number(n) => Kind::Number(n),
            OverviewAction::Direction(edge) => Kind::Direction(pb::SnapEdge::from(edge) as i32),
            OverviewAction::Close => Kind::Close(pb::Empty {}),
            OverviewAction::Custom(action) => Kind::Custom(action),
            OverviewAction::ShowUnderPointer => Kind::ShowUnderPointer(pb::Empty {}),
            OverviewAction::SendWindow(send) => Kind::SendWindow(send.into()),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::OverviewAction> for OverviewAction {
    type Error = WireError;

    fn try_from(pb::OverviewAction { kind }: pb::OverviewAction) -> Result<Self, WireError> {
        use overview_action::Kind;
        Ok(match required(kind, "OverviewAction.kind")? {
            Kind::ShowGroup(pb::Empty {}) => Self::ShowGroup,
            Kind::ShowWindow(pb::Empty {}) => Self::ShowWindow,
            Kind::Step(by) => Self::Step(by),
            Kind::Number(n) => Self::Number(n),
            Kind::Direction(edge) => Self::Direction(snap_edge(edge, "OverviewAction.direction")?),
            Kind::Close(pb::Empty {}) => Self::Close,
            Kind::Custom(action) => Self::Custom(action),
            Kind::ShowUnderPointer(pb::Empty {}) => Self::ShowUnderPointer,
            Kind::SendWindow(send) => Self::SendWindow(send.try_into()?),
        })
    }
}

impl From<OverviewSend> for pb::OverviewSend {
    fn from(OverviewSend { window, to, follow }: OverviewSend) -> Self {
        use overview_send::{To, Window};
        Self {
            window: window.map(|window| match window {
                OverviewSendWindow::Dragged => Window::Dragged(pb::Empty {}),
                OverviewSendWindow::UnderPointer => Window::UnderPointer(pb::Empty {}),
                OverviewSendWindow::Chosen => Window::Chosen(pb::Empty {}),
            }),
            to: to.map(|to| match to {
                OverviewSendTarget::UnderPointer => To::ToUnderPointer(pb::Empty {}),
                OverviewSendTarget::Chosen => To::ToChosen(pb::Empty {}),
                OverviewSendTarget::Number(n) => To::ToNumber(n),
                OverviewSendTarget::Direction(edge) => {
                    To::ToDirection(pb::SnapEdge::from(edge) as i32)
                }
            }),
            follow,
        }
    }
}

/// A send's oneofs, each absent or of its kinds (a missing one is the shape check's).
impl TryFrom<pb::OverviewSend> for OverviewSend {
    type Error = WireError;

    fn try_from(
        pb::OverviewSend { window, to, follow }: pb::OverviewSend,
    ) -> Result<Self, WireError> {
        use overview_send::{To, Window};
        Ok(Self {
            window: window.map(|window| match window {
                Window::Dragged(pb::Empty {}) => OverviewSendWindow::Dragged,
                Window::UnderPointer(pb::Empty {}) => OverviewSendWindow::UnderPointer,
                Window::Chosen(pb::Empty {}) => OverviewSendWindow::Chosen,
            }),
            to: to
                .map(|to| -> Result<_, WireError> {
                    Ok(match to {
                        To::ToUnderPointer(pb::Empty {}) => OverviewSendTarget::UnderPointer,
                        To::ToChosen(pb::Empty {}) => OverviewSendTarget::Chosen,
                        To::ToNumber(n) => OverviewSendTarget::Number(n),
                        To::ToDirection(edge) => OverviewSendTarget::Direction(snap_edge(
                            edge,
                            "OverviewSend.to_direction",
                        )?),
                    })
                })
                .transpose()?,
            follow,
        })
    }
}

impl From<OverviewInput> for pb::OverviewInput {
    fn from(OverviewInput { on, action }: OverviewInput) -> Self {
        let on = match on {
            OverviewTrigger::Key(key) => overview_input::On::Key(key),
            OverviewTrigger::Click(node) => overview_input::On::Click(node),
            OverviewTrigger::Release => overview_input::On::Release(pb::Empty {}),
            OverviewTrigger::Drop(node) => overview_input::On::Drop(node),
        };
        Self {
            on: Some(on),
            action: action.map(Into::into),
        }
    }
}

impl TryFrom<pb::OverviewInput> for OverviewInput {
    type Error = WireError;

    fn try_from(pb::OverviewInput { on, action }: pb::OverviewInput) -> Result<Self, WireError> {
        let on = match required(on, "OverviewInput.on")? {
            overview_input::On::Key(key) => OverviewTrigger::Key(key),
            overview_input::On::Click(node) => OverviewTrigger::Click(node),
            overview_input::On::Release(pb::Empty {}) => OverviewTrigger::Release,
            overview_input::On::Drop(node) => OverviewTrigger::Drop(node),
        };
        Ok(Self {
            on,
            action: action.map(OverviewAction::try_from).transpose()?,
        })
    }
}

impl From<OverviewPaging> for pb::OverviewPaging {
    fn from(OverviewPaging { period, reversed }: OverviewPaging) -> Self {
        Self { period, reversed }
    }
}

impl From<pb::OverviewPaging> for OverviewPaging {
    fn from(pb::OverviewPaging { period, reversed }: pb::OverviewPaging) -> Self {
        Self { period, reversed }
    }
}

impl From<OverviewDrag> for pb::OverviewDrag {
    fn from(
        OverviewDrag {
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
        }: OverviewDrag,
    ) -> Self {
        Self {
            scale_x,
            scale_y,
            scale_x_from_config: scale_x_from_config.unwrap_or_default(),
            scale_y_from_config: scale_y_from_config.unwrap_or_default(),
            min_y,
            max_y,
            snap_to: snap_to.map(|snap| match snap {
                OverviewSnap::Multiple(of) => overview_drag::SnapTo::Snap(of),
                OverviewSnap::Pages(pages) => overview_drag::SnapTo::Pages(pages.into()),
            }),
            snap_animation: snap_animation.map(Into::into),
            snap_animation_from_config: snap_animation_from_config.unwrap_or_default(),
            on_release: on_release.map(Into::into),
        }
    }
}

impl TryFrom<pb::OverviewDrag> for OverviewDrag {
    type Error = WireError;

    fn try_from(
        pb::OverviewDrag {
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
        }: pb::OverviewDrag,
    ) -> Result<Self, WireError> {
        Ok(Self {
            scale_x,
            scale_y,
            scale_x_from_config: path(scale_x_from_config),
            scale_y_from_config: path(scale_y_from_config),
            min_y,
            max_y,
            snap_to: snap_to.map(|snap| match snap {
                overview_drag::SnapTo::Snap(of) => OverviewSnap::Multiple(of),
                overview_drag::SnapTo::Pages(pages) => OverviewSnap::Pages(pages.into()),
            }),
            snap_animation: animation(snap_animation)?,
            snap_animation_from_config: path(snap_animation_from_config),
            on_release: on_release.map(OverviewAction::try_from).transpose()?,
        })
    }
}

impl From<OverviewWheel> for pb::OverviewWheel {
    fn from(
        OverviewWheel {
            step,
            step_from_config,
            min,
            max,
        }: OverviewWheel,
    ) -> Self {
        Self {
            step,
            step_from_config: step_from_config.unwrap_or_default(),
            min,
            max,
        }
    }
}

impl From<pb::OverviewWheel> for OverviewWheel {
    fn from(
        pb::OverviewWheel {
            step,
            step_from_config,
            min,
            max,
        }: pb::OverviewWheel,
    ) -> Self {
        Self {
            step,
            step_from_config: path(step_from_config),
            min,
            max,
        }
    }
}

impl From<OverviewEntry> for pb::OverviewEntry {
    fn from(
        OverviewEntry {
            kind,
            flags,
            config_action,
        }: OverviewEntry,
    ) -> Self {
        let kind = match kind {
            OverviewOpener::Key(key) => overview_entry::Kind::Key(key),
            OverviewOpener::Pointer(OverviewPointerEntry { modifiers, button }) => {
                overview_entry::Kind::Pointer(pb::OverviewPointerEntry { modifiers, button })
            }
        };
        Self {
            kind: Some(kind),
            flags: Some(flags.into()),
            config_action: config_action.unwrap_or_default(),
        }
    }
}

impl TryFrom<pb::OverviewEntry> for OverviewEntry {
    type Error = WireError;

    fn try_from(
        pb::OverviewEntry {
            kind,
            flags,
            config_action,
        }: pb::OverviewEntry,
    ) -> Result<Self, WireError> {
        let kind = match required(kind, "OverviewEntry.kind")? {
            overview_entry::Kind::Key(key) => OverviewOpener::Key(key),
            overview_entry::Kind::Pointer(pb::OverviewPointerEntry { modifiers, button }) => {
                OverviewOpener::Pointer(OverviewPointerEntry { modifiers, button })
            }
        };
        Ok(Self {
            kind,
            flags: flags.map(Into::into).unwrap_or_default(),
            config_action: path(config_action),
        })
    }
}

impl From<OverviewBody> for pb::OverviewBody {
    fn from(
        OverviewBody {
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
        }: OverviewBody,
    ) -> Self {
        Self {
            entry: entry.map(Into::into),
            source: pb::OverviewSource::from(source) as i32,
            closing: pb::OverviewClosing::from(closing) as i32,
            holds_modifiers,
            shows_group_switch,
            group_cause: pb::GroupSwitchCause::from(group_cause) as i32,
            window_source: pb::ActivationSource::from(window_source) as i32,
            background,
            nodes: nodes.into_iter().map(Into::into).collect(),
            frame: frame.map(Into::into),
            inputs: inputs.into_iter().map(Into::into).collect(),
            drag: drag.map(Into::into),
            wheel: wheel.map(Into::into),
            open_animation: open_animation.map(Into::into),
            mode_values: mode_values.into_iter().map(Into::into).collect(),
            item_values: item_values.into_iter().map(Into::into).collect(),
            background_from_config: background_from_config.unwrap_or_default(),
            open_animation_from_config: open_animation_from_config.unwrap_or_default(),
            pointer_chooses,
        }
    }
}

impl TryFrom<pb::OverviewBody> for OverviewBody {
    type Error = WireError;

    fn try_from(
        pb::OverviewBody {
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
        }: pb::OverviewBody,
    ) -> Result<Self, WireError> {
        Ok(Self {
            entry: entry.map(OverviewEntry::try_from).transpose()?,
            source: overview_source(source, "OverviewBody.source")?,
            closing: overview_closing(closing, "OverviewBody.closing")?,
            holds_modifiers,
            shows_group_switch,
            group_cause: group_switch_cause(group_cause, "OverviewBody.group_cause")?,
            window_source: activation_source(window_source, "OverviewBody.window_source")?.ok_or(
                WireError::BadEnum {
                    field: "OverviewBody.window_source",
                    value: window_source,
                },
            )?,
            background,
            nodes: each(nodes)?,
            frame: program(frame)?,
            inputs: each(inputs)?,
            drag: drag.map(OverviewDrag::try_from).transpose()?,
            wheel: wheel.map(Into::into),
            open_animation: animation(open_animation)?,
            mode_values: each(mode_values)?,
            item_values: each(item_values)?,
            background_from_config: path(background_from_config),
            open_animation_from_config: path(open_animation_from_config),
            pointer_chooses,
        })
    }
}

impl From<DeclareOverview> for pb::DeclareOverview {
    fn from(
        DeclareOverview {
            id,
            body,
            default_package,
            revision,
        }: DeclareOverview,
    ) -> Self {
        Self {
            id: Some(id.into()),
            body: body.map(Into::into),
            default_package,
            revision,
        }
    }
}

impl TryFrom<pb::DeclareOverview> for DeclareOverview {
    type Error = WireError;

    fn try_from(
        pb::DeclareOverview {
            id,
            body,
            default_package,
            revision,
        }: pb::DeclareOverview,
    ) -> Result<Self, WireError> {
        Ok(Self {
            id: required(id, "DeclareOverview.id")?.into(),
            body: body.map(OverviewBody::try_from).transpose()?,
            default_package,
            revision,
        })
    }
}

impl From<OverviewCommand> for pb::OverviewCommand {
    fn from(
        OverviewCommand {
            mode,
            kind,
            instance,
            request,
        }: OverviewCommand,
    ) -> Self {
        Self {
            mode: Some(mode.into()),
            kind: Some(match kind {
                OverviewCommandKind::Close => overview_command::Kind::Close(pb::Empty {}),
                OverviewCommandKind::Choose => overview_command::Kind::Choose(pb::Empty {}),
            }),
            instance,
            request,
        }
    }
}

impl TryFrom<pb::OverviewCommand> for OverviewCommand {
    type Error = WireError;

    fn try_from(
        pb::OverviewCommand {
            mode,
            kind,
            instance,
            request,
        }: pb::OverviewCommand,
    ) -> Result<Self, WireError> {
        Ok(Self {
            mode: required(mode, "OverviewCommand.mode")?.into(),
            kind: match required(kind, "OverviewCommand.kind")? {
                overview_command::Kind::Close(pb::Empty {}) => OverviewCommandKind::Close,
                overview_command::Kind::Choose(pb::Empty {}) => OverviewCommandKind::Choose,
            },
            instance,
            request,
        })
    }
}

impl From<OverviewCustom> for pb::OverviewCustom {
    fn from(
        OverviewCustom {
            mode,
            action,
            window,
            group,
            output,
            revision,
            instance,
            request,
        }: OverviewCustom,
    ) -> Self {
        Self {
            mode: Some(mode.into()),
            action,
            window: window.map(Into::into),
            group: group.map(Into::into),
            output: Some(output.into()),
            revision,
            instance,
            request,
        }
    }
}

impl TryFrom<pb::OverviewCustom> for OverviewCustom {
    type Error = WireError;

    fn try_from(
        pb::OverviewCustom {
            mode,
            action,
            window,
            group,
            output,
            revision,
            instance,
            request,
        }: pb::OverviewCustom,
    ) -> Result<Self, WireError> {
        Ok(Self {
            mode: required(mode, "OverviewCustom.mode")?.into(),
            action,
            window: window.map(Into::into),
            group: group.map(Into::into),
            output: required(output, "OverviewCustom.output")?.into(),
            revision,
            instance,
            request,
        })
    }
}
