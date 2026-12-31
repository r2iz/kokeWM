// SPDX-License-Identifier: GPL-3.0-or-later
//! The contract to its prost messages and back. Every struct is destructured without `..`
//! and every enum matched without `_`, so that a field or a variant added on one side alone
//! fails to compile. Towards the contract, a required field that is absent, an empty oneof
//! and an UNSPECIFIED or unknown enum value are refused.

/// An enum of the contract and its wire enum, value for value: the contract's to the wire's,
/// and a function that reads the wire's (refusing UNSPECIFIED and unknown values).
macro_rules! wire_enum {
    ($vis:vis $read:ident: $contract:ident <-> $pb:ident { $($value:ident),+ $(,)? }) => {
        impl From<$contract> for pb::$pb {
            fn from(value: $contract) -> Self {
                match value {
                    $($contract::$value => Self::$value,)+
                }
            }
        }

        $vis fn $read(value: i32, field: &'static str) -> Result<$contract, WireError> {
            match pb::$pb::try_from(value) {
                $(Ok(pb::$pb::$value) => Ok($contract::$value),)+
                Ok(pb::$pb::Unspecified) | Err(_) => Err(WireError::BadEnum { field, value }),
            }
        }
    };
}

mod animation;
mod cursor;
mod declarations;
mod delta;
mod effect;
mod overlay;
mod overview;
mod shader;
mod simulation;
mod ui;

use super::WireError;
use super::pb;
use super::pb::{
    binding_action, command, event, from_policy, interactive_kind, reply, request, to_policy,
    window_action,
};
use crate::contract::{
    ActivateGroupReply, ActivationSource, ActivationToken, Answer, BindingAction, BindingDecl,
    BindingFlags, BindingRefusal, CallbackId, ChangeReason, Command, DecorationMode, Event,
    FromPolicy, GroupSwitchCause, HeadIdentity, Hello, Home, HoverCause, InteractiveKind,
    ManageHints, ManageReply, OutputInfo, OwnerKind, Point, PolicyOutputId, PolicyWindowId, Rect,
    RefusedBinding, Reply, Request, RequestKind, ResizeEdges, SessionEvent, Size, TiledEdges,
    ToPolicy, UiLimits, WindowAction, WindowInfo, WindowState, World,
};
use animation::spec;

/// The value of a field the contract requires.
fn required<T>(field: Option<T>, name: &'static str) -> Result<T, WireError> {
    field.ok_or(WireError::Missing(name))
}

/// Converts each of `items`, refusing all of them if one is refused.
fn each<P, C: TryFrom<P, Error = WireError>>(items: Vec<P>) -> Result<Vec<C>, WireError> {
    items.into_iter().map(C::try_from).collect()
}

// --- Ids and geometry: the same values on both sides. ---

impl From<PolicyWindowId> for pb::PolicyWindowId {
    fn from(PolicyWindowId { index, generation }: PolicyWindowId) -> Self {
        Self { index, generation }
    }
}

impl From<pb::PolicyWindowId> for PolicyWindowId {
    fn from(pb::PolicyWindowId { index, generation }: pb::PolicyWindowId) -> Self {
        Self { index, generation }
    }
}

impl From<PolicyOutputId> for pb::PolicyOutputId {
    fn from(PolicyOutputId(value): PolicyOutputId) -> Self {
        Self { value }
    }
}

impl From<pb::PolicyOutputId> for PolicyOutputId {
    fn from(pb::PolicyOutputId { value }: pb::PolicyOutputId) -> Self {
        Self(value)
    }
}

impl From<CallbackId> for pb::CallbackId {
    fn from(CallbackId(value): CallbackId) -> Self {
        Self { value }
    }
}

impl From<pb::CallbackId> for CallbackId {
    fn from(pb::CallbackId { value }: pb::CallbackId) -> Self {
        Self(value)
    }
}

impl From<Rect> for pb::Rect {
    fn from(
        Rect {
            x,
            y,
            width,
            height,
        }: Rect,
    ) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

impl From<pb::Rect> for Rect {
    fn from(
        pb::Rect {
            x,
            y,
            width,
            height,
        }: pb::Rect,
    ) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

impl From<Size> for pb::Size {
    fn from(Size { width, height }: Size) -> Self {
        Self { width, height }
    }
}

impl From<pb::Size> for Size {
    fn from(pb::Size { width, height }: pb::Size) -> Self {
        Self { width, height }
    }
}

impl From<Point> for pb::Point {
    fn from(Point { x, y }: Point) -> Self {
        Self { x, y }
    }
}

impl From<pb::Point> for Point {
    fn from(pb::Point { x, y }: pb::Point) -> Self {
        Self { x, y }
    }
}

impl From<HeadIdentity> for pb::HeadIdentity {
    fn from(
        HeadIdentity {
            make,
            model,
            serial,
            connector,
        }: HeadIdentity,
    ) -> Self {
        Self {
            make,
            model,
            serial,
            connector,
        }
    }
}

impl From<pb::HeadIdentity> for HeadIdentity {
    fn from(
        pb::HeadIdentity {
            make,
            model,
            serial,
            connector,
        }: pb::HeadIdentity,
    ) -> Self {
        Self {
            make,
            model,
            serial,
            connector,
        }
    }
}

impl From<ResizeEdges> for pb::ResizeEdges {
    fn from(
        ResizeEdges {
            top,
            bottom,
            left,
            right,
        }: ResizeEdges,
    ) -> Self {
        Self {
            top,
            bottom,
            left,
            right,
        }
    }
}

impl From<pb::ResizeEdges> for ResizeEdges {
    fn from(
        pb::ResizeEdges {
            top,
            bottom,
            left,
            right,
        }: pb::ResizeEdges,
    ) -> Self {
        Self {
            top,
            bottom,
            left,
            right,
        }
    }
}

impl From<pb::TiledEdges> for TiledEdges {
    fn from(
        pb::TiledEdges {
            top,
            bottom,
            left,
            right,
        }: pb::TiledEdges,
    ) -> Self {
        Self {
            top,
            bottom,
            left,
            right,
        }
    }
}

/// `edges` as the wire has them: absent when none is tiled.
fn tiled_edges(edges: TiledEdges) -> Option<pb::TiledEdges> {
    let TiledEdges {
        top,
        bottom,
        left,
        right,
    } = edges;
    (!edges.is_none()).then_some(pb::TiledEdges {
        top,
        bottom,
        left,
        right,
    })
}

impl From<ActivationToken> for pb::ActivationToken {
    fn from(
        ActivationToken {
            from_focused,
            from_press,
        }: ActivationToken,
    ) -> Self {
        Self {
            from_focused,
            from_press,
        }
    }
}

impl From<pb::ActivationToken> for ActivationToken {
    fn from(
        pb::ActivationToken {
            from_focused,
            from_press,
        }: pb::ActivationToken,
    ) -> Self {
        Self {
            from_focused,
            from_press,
        }
    }
}

impl From<BindingFlags> for pb::BindingFlags {
    fn from(
        BindingFlags {
            repeat,
            when_locked,
            when_inhibited,
        }: BindingFlags,
    ) -> Self {
        Self {
            repeat,
            when_locked,
            when_inhibited,
        }
    }
}

impl From<pb::BindingFlags> for BindingFlags {
    fn from(
        pb::BindingFlags {
            repeat,
            when_locked,
            when_inhibited,
        }: pb::BindingFlags,
    ) -> Self {
        Self {
            repeat,
            when_locked,
            when_inhibited,
        }
    }
}

// --- Enums: an i32 on the wire, of which 0 (UNSPECIFIED) and unknown values are refused. ---

impl From<WindowState> for pb::WindowState {
    fn from(state: WindowState) -> Self {
        match state {
            WindowState::Normal => Self::Normal,
            WindowState::Maximized => Self::Maximized,
            WindowState::Fullscreen => Self::Fullscreen,
        }
    }
}

fn window_state(value: i32, field: &'static str) -> Result<WindowState, WireError> {
    match pb::WindowState::try_from(value) {
        Ok(pb::WindowState::Normal) => Ok(WindowState::Normal),
        Ok(pb::WindowState::Maximized) => Ok(WindowState::Maximized),
        Ok(pb::WindowState::Fullscreen) => Ok(WindowState::Fullscreen),
        Ok(pb::WindowState::Unspecified) | Err(_) => Err(WireError::BadEnum { field, value }),
    }
}

impl From<OwnerKind> for pb::OwnerKind {
    fn from(kind: OwnerKind) -> Self {
        match kind {
            OwnerKind::None => Self::None,
            OwnerKind::Window => Self::Window,
            OwnerKind::Popup => Self::Popup,
            OwnerKind::Layer => Self::Layer,
            OwnerKind::Lock => Self::Lock,
        }
    }
}

fn owner_kind(value: i32, field: &'static str) -> Result<OwnerKind, WireError> {
    match pb::OwnerKind::try_from(value) {
        Ok(pb::OwnerKind::None) => Ok(OwnerKind::None),
        Ok(pb::OwnerKind::Window) => Ok(OwnerKind::Window),
        Ok(pb::OwnerKind::Popup) => Ok(OwnerKind::Popup),
        Ok(pb::OwnerKind::Layer) => Ok(OwnerKind::Layer),
        Ok(pb::OwnerKind::Lock) => Ok(OwnerKind::Lock),
        Ok(pb::OwnerKind::Unspecified) | Err(_) => Err(WireError::BadEnum { field, value }),
    }
}

impl From<ChangeReason> for pb::ChangeReason {
    fn from(reason: ChangeReason) -> Self {
        match reason {
            ChangeReason::Client => Self::Client,
            ChangeReason::Policy => Self::Policy,
            ChangeReason::Interactive => Self::Interactive,
            ChangeReason::Rehomed => Self::Rehomed,
        }
    }
}

fn change_reason(value: i32, field: &'static str) -> Result<ChangeReason, WireError> {
    match pb::ChangeReason::try_from(value) {
        Ok(pb::ChangeReason::Client) => Ok(ChangeReason::Client),
        Ok(pb::ChangeReason::Policy) => Ok(ChangeReason::Policy),
        Ok(pb::ChangeReason::Interactive) => Ok(ChangeReason::Interactive),
        Ok(pb::ChangeReason::Rehomed) => Ok(ChangeReason::Rehomed),
        Ok(pb::ChangeReason::Unspecified) | Err(_) => Err(WireError::BadEnum { field, value }),
    }
}

impl From<SessionEvent> for pb::SessionEvent {
    fn from(event: SessionEvent) -> Self {
        match event {
            SessionEvent::Locked => Self::Locked,
            SessionEvent::Unlocked => Self::Unlocked,
        }
    }
}

fn session_event(value: i32, field: &'static str) -> Result<SessionEvent, WireError> {
    match pb::SessionEvent::try_from(value) {
        Ok(pb::SessionEvent::Locked) => Ok(SessionEvent::Locked),
        Ok(pb::SessionEvent::Unlocked) => Ok(SessionEvent::Unlocked),
        Ok(pb::SessionEvent::Unspecified) | Err(_) => Err(WireError::BadEnum { field, value }),
    }
}

impl From<BindingRefusal> for pb::BindingRefusal {
    fn from(reason: BindingRefusal) -> Self {
        match reason {
            BindingRefusal::Unreadable => Self::Unreadable,
            BindingRefusal::Emergency => Self::Emergency,
            BindingRefusal::Configured => Self::Configured,
            BindingRefusal::Duplicate => Self::Duplicate,
            BindingRefusal::InputMethodKey => Self::InputMethodKey,
        }
    }
}

fn binding_refusal(value: i32, field: &'static str) -> Result<BindingRefusal, WireError> {
    match pb::BindingRefusal::try_from(value) {
        Ok(pb::BindingRefusal::Unreadable) => Ok(BindingRefusal::Unreadable),
        Ok(pb::BindingRefusal::Emergency) => Ok(BindingRefusal::Emergency),
        Ok(pb::BindingRefusal::Configured) => Ok(BindingRefusal::Configured),
        Ok(pb::BindingRefusal::Duplicate) => Ok(BindingRefusal::Duplicate),
        Ok(pb::BindingRefusal::InputMethodKey) => Ok(BindingRefusal::InputMethodKey),
        Ok(pb::BindingRefusal::Unspecified) | Err(_) => Err(WireError::BadEnum { field, value }),
    }
}

impl From<DecorationMode> for pb::DecorationMode {
    fn from(mode: DecorationMode) -> Self {
        match mode {
            DecorationMode::Client => Self::Client,
            DecorationMode::Server => Self::Server,
        }
    }
}

fn decoration_mode(value: i32, field: &'static str) -> Result<DecorationMode, WireError> {
    match pb::DecorationMode::try_from(value) {
        Ok(pb::DecorationMode::Client) => Ok(DecorationMode::Client),
        Ok(pb::DecorationMode::Server) => Ok(DecorationMode::Server),
        Ok(pb::DecorationMode::Unspecified) | Err(_) => Err(WireError::BadEnum { field, value }),
    }
}

impl From<ActivationSource> for pb::ActivationSource {
    fn from(source: ActivationSource) -> Self {
        match source {
            ActivationSource::Client => Self::Client,
            ActivationSource::Overview => Self::Overview,
            ActivationSource::Switcher => Self::Switcher,
        }
    }
}

/// The source of an activation: 0 is a version 1 request's, which names none.
pub(super) fn activation_source(
    value: i32,
    field: &'static str,
) -> Result<Option<ActivationSource>, WireError> {
    match pb::ActivationSource::try_from(value) {
        Ok(pb::ActivationSource::Unspecified) => Ok(None),
        Ok(pb::ActivationSource::Client) => Ok(Some(ActivationSource::Client)),
        Ok(pb::ActivationSource::Overview) => Ok(Some(ActivationSource::Overview)),
        Ok(pb::ActivationSource::Switcher) => Ok(Some(ActivationSource::Switcher)),
        Err(_) => Err(WireError::BadEnum { field, value }),
    }
}

impl From<GroupSwitchCause> for pb::GroupSwitchCause {
    fn from(cause: GroupSwitchCause) -> Self {
        match cause {
            GroupSwitchCause::Expo => Self::Expo,
            GroupSwitchCause::Cube => Self::Cube,
            GroupSwitchCause::ExtWorkspace => Self::ExtWorkspace,
            GroupSwitchCause::Builtin => Self::Builtin,
        }
    }
}

pub(super) fn group_switch_cause(
    value: i32,
    field: &'static str,
) -> Result<GroupSwitchCause, WireError> {
    match pb::GroupSwitchCause::try_from(value) {
        Ok(pb::GroupSwitchCause::Expo) => Ok(GroupSwitchCause::Expo),
        Ok(pb::GroupSwitchCause::Cube) => Ok(GroupSwitchCause::Cube),
        Ok(pb::GroupSwitchCause::ExtWorkspace) => Ok(GroupSwitchCause::ExtWorkspace),
        Ok(pb::GroupSwitchCause::Builtin) => Ok(GroupSwitchCause::Builtin),
        Ok(pb::GroupSwitchCause::Unspecified) | Err(_) => Err(WireError::BadEnum { field, value }),
    }
}

// --- The world. ---

impl From<OutputInfo> for pb::OutputInfo {
    fn from(
        OutputInfo {
            id,
            identity,
            rect,
            usable,
            scale,
            powered,
            active_group,
        }: OutputInfo,
    ) -> Self {
        Self {
            id: Some(id.into()),
            identity: Some(identity.into()),
            rect: Some(rect.into()),
            usable: Some(usable.into()),
            scale,
            powered,
            active_group: active_group.map(Into::into),
        }
    }
}

impl TryFrom<pb::OutputInfo> for OutputInfo {
    type Error = WireError;

    fn try_from(
        pb::OutputInfo {
            id,
            identity,
            rect,
            usable,
            scale,
            powered,
            active_group,
        }: pb::OutputInfo,
    ) -> Result<Self, WireError> {
        Ok(Self {
            id: required(id, "OutputInfo.id")?.into(),
            identity: required(identity, "OutputInfo.identity")?.into(),
            rect: required(rect, "OutputInfo.rect")?.into(),
            usable: required(usable, "OutputInfo.usable")?.into(),
            scale,
            powered,
            active_group: active_group.map(Into::into),
        })
    }
}

impl From<Home> for pb::Home {
    fn from(Home { head, rect }: Home) -> Self {
        Self {
            head: Some(head.into()),
            rect: Some(rect.into()),
        }
    }
}

impl TryFrom<pb::Home> for Home {
    type Error = WireError;

    fn try_from(pb::Home { head, rect }: pb::Home) -> Result<Self, WireError> {
        Ok(Self {
            head: required(head, "Home.head")?.into(),
            rect: required(rect, "Home.rect")?.into(),
        })
    }
}

impl From<WindowInfo> for pb::WindowInfo {
    fn from(
        WindowInfo {
            id,
            app_id,
            title,
            rect,
            output,
            state,
            minimized,
            hidden_by_policy,
            parent,
            home,
            tag,
            group,
            modal,
            toplevel_tag,
            toplevel_description,
        }: WindowInfo,
    ) -> Self {
        Self {
            id: Some(id.into()),
            app_id,
            title,
            rect: Some(rect.into()),
            output: output.map(Into::into),
            state: pb::WindowState::from(state) as i32,
            minimized,
            hidden_by_policy,
            parent: parent.map(Into::into),
            home: home.map(Into::into),
            tag,
            group: group.map(Into::into),
            modal,
            toplevel_tag,
            toplevel_description,
        }
    }
}

impl TryFrom<pb::WindowInfo> for WindowInfo {
    type Error = WireError;

    fn try_from(
        pb::WindowInfo {
            id,
            app_id,
            title,
            rect,
            output,
            state,
            minimized,
            hidden_by_policy,
            parent,
            home,
            tag,
            group,
            modal,
            toplevel_tag,
            toplevel_description,
        }: pb::WindowInfo,
    ) -> Result<Self, WireError> {
        Ok(Self {
            id: required(id, "WindowInfo.id")?.into(),
            app_id,
            title,
            rect: required(rect, "WindowInfo.rect")?.into(),
            output: output.map(Into::into),
            state: window_state(state, "WindowInfo.state")?,
            minimized,
            hidden_by_policy,
            parent: parent.map(Into::into),
            home: home.map(Home::try_from).transpose()?,
            tag,
            group: group.map(Into::into),
            modal,
            toplevel_tag,
            toplevel_description,
        })
    }
}

// The deprecated `World.pointer` is read and written here only: version 1 sends it.
#[allow(deprecated)]
impl From<World> for pb::World {
    fn from(
        World {
            serial,
            outputs,
            windows,
            stack,
            window_focus,
            keyboard_owner_kind,
            pointer,
            groups,
        }: World,
    ) -> Self {
        Self {
            serial,
            outputs: outputs.into_iter().map(Into::into).collect(),
            windows: windows.into_iter().map(Into::into).collect(),
            stack: stack.into_iter().map(Into::into).collect(),
            window_focus: window_focus.map(Into::into),
            keyboard_owner_kind: pb::OwnerKind::from(keyboard_owner_kind) as i32,
            pointer: pointer.map(Into::into),
            groups: groups.into_iter().map(Into::into).collect(),
        }
    }
}

#[allow(deprecated)]
impl TryFrom<pb::World> for World {
    type Error = WireError;

    fn try_from(
        pb::World {
            serial,
            outputs,
            windows,
            stack,
            window_focus,
            keyboard_owner_kind,
            pointer,
            groups,
        }: pb::World,
    ) -> Result<Self, WireError> {
        Ok(Self {
            serial,
            outputs: each(outputs)?,
            windows: each(windows)?,
            stack: stack.into_iter().map(Into::into).collect(),
            window_focus: window_focus.map(Into::into),
            keyboard_owner_kind: owner_kind(keyboard_owner_kind, "World.keyboard_owner_kind")?,
            pointer: pointer.map(Into::into),
            groups: each(groups)?,
        })
    }
}

// --- Events. ---

impl From<InteractiveKind> for pb::InteractiveKind {
    fn from(kind: InteractiveKind) -> Self {
        let kind = match kind {
            InteractiveKind::Move => interactive_kind::Kind::Move(pb::Empty {}),
            InteractiveKind::Resize(edges) => interactive_kind::Kind::Resize(edges.into()),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::InteractiveKind> for InteractiveKind {
    type Error = WireError;

    fn try_from(pb::InteractiveKind { kind }: pb::InteractiveKind) -> Result<Self, WireError> {
        Ok(match required(kind, "InteractiveKind.kind")? {
            interactive_kind::Kind::Move(pb::Empty {}) => Self::Move,
            interactive_kind::Kind::Resize(edges) => Self::Resize(edges.into()),
        })
    }
}

wire_enum!(hover_cause: HoverCause <-> HoverCause { Motion, Scene, MotionUnfocused });

impl From<Event> for pb::Event {
    fn from(event: Event) -> Self {
        let kind = match event {
            Event::WindowMapped(info) => event::Kind::WindowMapped(info.into()),
            Event::WindowUnmapped(id) => event::Kind::WindowUnmapped(id.into()),
            Event::WindowChanged {
                info,
                reason,
                snap_zone,
                overview,
            } => event::Kind::WindowChanged(pb::WindowChanged {
                info: Some(info.into()),
                reason: pb::ChangeReason::from(reason) as i32,
                snap_zone: snap_zone.map(Into::into),
                overview: overview.map(Into::into),
            }),
            Event::GeometryTaken { id, rect } => event::Kind::GeometryTaken(pb::GeometryTaken {
                id: Some(id.into()),
                rect: Some(rect.into()),
            }),
            Event::FocusChanged(id) => event::Kind::FocusChanged(pb::FocusChanged {
                id: id.map(Into::into),
            }),
            Event::OutputsChanged(outputs) => event::Kind::OutputsChanged(pb::OutputsChanged {
                outputs: outputs.into_iter().map(Into::into).collect(),
            }),
            Event::InteractiveStarted { id, kind, pointer } => {
                event::Kind::InteractiveStarted(pb::InteractiveStarted {
                    id: Some(id.into()),
                    kind: Some(kind.into()),
                    pointer: pointer.map(Into::into),
                })
            }
            Event::ModifiersReleased => event::Kind::ModifiersReleased(pb::Empty {}),
            Event::Session(session) => event::Kind::Session(pb::SessionEvent::from(session) as i32),
            Event::BindingsRefused(refused) => event::Kind::BindingsRefused(pb::BindingsRefused {
                bindings: refused.into_iter().map(Into::into).collect(),
            }),
            Event::DeclarationsRefused(refused) => {
                event::Kind::DeclarationsRefused(pb::DeclarationsRefused {
                    declarations: refused.into_iter().map(Into::into).collect(),
                })
            }
            Event::AnswerDropped { seq } => event::Kind::AnswerDropped(pb::AnswerDropped { seq }),
            Event::ImagesEvicted { keys } => event::Kind::ImagesEvicted(pb::ImagesEvicted { keys }),
            Event::Ui(ui) => event::Kind::Ui(ui.into()),
            Event::UiState(notice) => event::Kind::UiState(notice.into()),
            Event::OverviewCustom(custom) => event::Kind::OverviewCustom(custom.into()),
            Event::ShaderRejected(rejected) => event::Kind::ShaderRejected(rejected.into()),
            Event::PointerHover {
                window,
                cause,
                pointer,
            } => event::Kind::PointerHover(pb::PointerHover {
                window: window.map(Into::into),
                cause: pb::HoverCause::from(cause) as i32,
                pointer: Some(pointer.into()),
            }),
            Event::Bell(window) => event::Kind::Bell(pb::Bell {
                window: window.map(Into::into),
            }),
            Event::Message(message) => event::Kind::Message(message.into()),
        };
        Self { kind: Some(kind) }
    }
}

impl From<RefusedBinding> for pb::RefusedBinding {
    fn from(
        RefusedBinding {
            spec,
            reason,
            detail,
        }: RefusedBinding,
    ) -> Self {
        Self {
            spec,
            reason: pb::BindingRefusal::from(reason) as i32,
            detail,
        }
    }
}

impl TryFrom<pb::RefusedBinding> for RefusedBinding {
    type Error = WireError;

    fn try_from(
        pb::RefusedBinding {
            spec,
            reason,
            detail,
        }: pb::RefusedBinding,
    ) -> Result<Self, WireError> {
        Ok(Self {
            spec,
            reason: binding_refusal(reason, "RefusedBinding.reason")?,
            detail,
        })
    }
}

impl TryFrom<pb::Event> for Event {
    type Error = WireError;

    fn try_from(pb::Event { kind }: pb::Event) -> Result<Self, WireError> {
        Ok(match required(kind, "Event.kind")? {
            event::Kind::WindowMapped(info) => Self::WindowMapped(info.try_into()?),
            event::Kind::WindowUnmapped(id) => Self::WindowUnmapped(id.into()),
            event::Kind::WindowChanged(pb::WindowChanged {
                info,
                reason,
                snap_zone,
                overview,
            }) => Self::WindowChanged {
                info: required(info, "WindowChanged.info")?.try_into()?,
                reason: change_reason(reason, "WindowChanged.reason")?,
                snap_zone: snap_zone.map(Into::into),
                overview: overview.map(Into::into),
            },
            event::Kind::GeometryTaken(pb::GeometryTaken { id, rect }) => Self::GeometryTaken {
                id: required(id, "GeometryTaken.id")?.into(),
                rect: required(rect, "GeometryTaken.rect")?.into(),
            },
            event::Kind::FocusChanged(pb::FocusChanged { id }) => {
                Self::FocusChanged(id.map(Into::into))
            }
            event::Kind::OutputsChanged(pb::OutputsChanged { outputs }) => {
                Self::OutputsChanged(each(outputs)?)
            }
            event::Kind::InteractiveStarted(pb::InteractiveStarted { id, kind, pointer }) => {
                Self::InteractiveStarted {
                    id: required(id, "InteractiveStarted.id")?.into(),
                    kind: required(kind, "InteractiveStarted.kind")?.try_into()?,
                    pointer: pointer.map(Into::into),
                }
            }
            event::Kind::ModifiersReleased(pb::Empty {}) => Self::ModifiersReleased,
            event::Kind::Session(value) => Self::Session(session_event(value, "Event.session")?),
            event::Kind::BindingsRefused(pb::BindingsRefused { bindings }) => {
                Self::BindingsRefused(each(bindings)?)
            }
            event::Kind::DeclarationsRefused(pb::DeclarationsRefused { declarations }) => {
                Self::DeclarationsRefused(each(declarations)?)
            }
            event::Kind::AnswerDropped(pb::AnswerDropped { seq }) => Self::AnswerDropped { seq },
            event::Kind::ImagesEvicted(pb::ImagesEvicted { keys }) => Self::ImagesEvicted { keys },
            event::Kind::Ui(ui) => Self::Ui(ui.try_into()?),
            event::Kind::UiState(notice) => Self::UiState(notice.try_into()?),
            event::Kind::OverviewCustom(custom) => Self::OverviewCustom(custom.try_into()?),
            event::Kind::ShaderRejected(rejected) => Self::ShaderRejected(rejected.try_into()?),
            event::Kind::PointerHover(pb::PointerHover {
                window,
                cause,
                pointer,
            }) => Self::PointerHover {
                window: window.map(Into::into),
                cause: hover_cause(cause, "PointerHover.cause")?,
                pointer: required(pointer, "PointerHover.pointer")?.into(),
            },
            event::Kind::Bell(pb::Bell { window }) => Self::Bell(window.map(Into::into)),
            event::Kind::Message(message) => Self::Message(message.into()),
        })
    }
}

// --- Requests. ---

impl From<ManageHints> for pb::ManageHints {
    fn from(
        ManageHints {
            app_id,
            title,
            parent,
            size,
            min_size,
            max_size,
            requested,
            modal,
            toplevel_tag,
            toplevel_description,
        }: ManageHints,
    ) -> Self {
        Self {
            app_id,
            title,
            parent: parent.map(Into::into),
            size: size.map(Into::into),
            min_size: min_size.map(Into::into),
            max_size: max_size.map(Into::into),
            requested: pb::WindowState::from(requested) as i32,
            modal,
            toplevel_tag,
            toplevel_description,
        }
    }
}

impl TryFrom<pb::ManageHints> for ManageHints {
    type Error = WireError;

    fn try_from(
        pb::ManageHints {
            app_id,
            title,
            parent,
            size,
            min_size,
            max_size,
            requested,
            modal,
            toplevel_tag,
            toplevel_description,
        }: pb::ManageHints,
    ) -> Result<Self, WireError> {
        Ok(Self {
            app_id,
            title,
            parent: parent.map(Into::into),
            size: size.map(Into::into),
            min_size: min_size.map(Into::into),
            max_size: max_size.map(Into::into),
            requested: window_state(requested, "ManageHints.requested")?,
            modal,
            toplevel_tag,
            toplevel_description,
        })
    }
}

impl From<RequestKind> for request::Kind {
    fn from(kind: RequestKind) -> Self {
        match kind {
            RequestKind::Manage { id, hints, pointer } => Self::Manage(pb::Manage {
                id: Some(id.into()),
                hints: Some(hints.into()),
                pointer: pointer.map(Into::into),
            }),
            RequestKind::Binding { callback, pointer } => Self::Binding(pb::Binding {
                callback: Some(callback.into()),
                pointer: pointer.map(Into::into),
            }),
            RequestKind::Activate {
                id,
                token,
                source,
                mode,
            } => Self::Activate(pb::Activate {
                id: Some(id.into()),
                token: token.map(Into::into),
                source: source.map_or(pb::ActivationSource::Unspecified, Into::into) as i32,
                mode: mode.map(Into::into),
            }),
            RequestKind::ActivateGroup {
                output,
                group,
                cause,
                mode,
            } => Self::ActivateGroup(pb::ActivateGroupRequest {
                output: Some(output.into()),
                group: Some(group.into()),
                cause: pb::GroupSwitchCause::from(cause) as i32,
                mode: mode.map(Into::into),
            }),
            RequestKind::Toplevel(request) => Self::Toplevel(request.into()),
        }
    }
}

impl TryFrom<request::Kind> for RequestKind {
    type Error = WireError;

    fn try_from(kind: request::Kind) -> Result<Self, WireError> {
        Ok(match kind {
            request::Kind::Manage(pb::Manage { id, hints, pointer }) => Self::Manage {
                id: required(id, "Manage.id")?.into(),
                hints: required(hints, "Manage.hints")?.try_into()?,
                pointer: pointer.map(Into::into),
            },
            request::Kind::Binding(pb::Binding { callback, pointer }) => Self::Binding {
                callback: required(callback, "Binding.callback")?.into(),
                pointer: pointer.map(Into::into),
            },
            request::Kind::Activate(pb::Activate {
                id,
                token,
                source,
                mode,
            }) => Self::Activate {
                id: required(id, "Activate.id")?.into(),
                token: token.map(Into::into),
                source: activation_source(source, "Activate.source")?,
                mode: mode.map(Into::into),
            },
            request::Kind::ActivateGroup(pb::ActivateGroupRequest {
                output,
                group,
                cause,
                mode,
            }) => Self::ActivateGroup {
                output: required(output, "ActivateGroupRequest.output")?.into(),
                group: required(group, "ActivateGroupRequest.group")?.into(),
                cause: group_switch_cause(cause, "ActivateGroupRequest.cause")?,
                mode: mode.map(Into::into),
            },
            request::Kind::Toplevel(request) => Self::Toplevel(request.try_into()?),
        })
    }
}

impl From<Request> for pb::Request {
    fn from(
        Request {
            seq,
            budget_ms,
            kind,
        }: Request,
    ) -> Self {
        Self {
            seq,
            budget_ms,
            kind: Some(kind.into()),
        }
    }
}

impl TryFrom<pb::Request> for Request {
    type Error = WireError;

    fn try_from(
        pb::Request {
            seq,
            budget_ms,
            kind,
        }: pb::Request,
    ) -> Result<Self, WireError> {
        Ok(Self {
            seq,
            budget_ms,
            kind: required(kind, "Request.kind")?.try_into()?,
        })
    }
}

// --- Replies and commands. ---

impl From<ManageReply> for pb::ManageReply {
    fn from(
        ManageReply {
            x,
            y,
            size,
            state,
            focus,
            decoration,
            open,
            group,
            tiled,
        }: ManageReply,
    ) -> Self {
        Self {
            x,
            y,
            size: size.map(Into::into),
            state: pb::WindowState::from(state) as i32,
            focus,
            decoration: pb::DecorationMode::from(decoration) as i32,
            open: open.map(Into::into),
            group: group.map(Into::into),
            tiled: tiled_edges(tiled),
        }
    }
}

impl TryFrom<pb::ManageReply> for ManageReply {
    type Error = WireError;

    fn try_from(
        pb::ManageReply {
            x,
            y,
            size,
            state,
            focus,
            decoration,
            open,
            group,
            tiled,
        }: pb::ManageReply,
    ) -> Result<Self, WireError> {
        Ok(Self {
            x,
            y,
            size: size.map(Into::into),
            state: window_state(state, "ManageReply.state")?,
            focus,
            decoration: decoration_mode(decoration, "ManageReply.decoration")?,
            open: spec(open)?,
            group: group.map(Into::into),
            tiled: tiled.map(Into::into).unwrap_or_default(),
        })
    }
}

impl From<Reply> for pb::Reply {
    fn from(reply: Reply) -> Self {
        let kind = match reply {
            Reply::Manage(manage) => reply::Kind::Manage(manage.into()),
            Reply::Commands(commands) => reply::Kind::Commands(commands.into()),
            Reply::Allow(allow) => reply::Kind::Allow(allow),
            Reply::ActivateGroup(ActivateGroupReply { allow, transition }) => {
                reply::Kind::ActivateGroup(pb::ActivateGroupReply {
                    allow,
                    transition: transition.map(Into::into),
                })
            }
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::Reply> for Reply {
    type Error = WireError;

    fn try_from(pb::Reply { kind }: pb::Reply) -> Result<Self, WireError> {
        Ok(match required(kind, "Reply.kind")? {
            reply::Kind::Manage(manage) => Self::Manage(manage.try_into()?),
            reply::Kind::Commands(pb::Commands { commands }) => Self::Commands(each(commands)?),
            reply::Kind::Allow(allow) => Self::Allow(allow),
            reply::Kind::ActivateGroup(pb::ActivateGroupReply { allow, transition }) => {
                Self::ActivateGroup(ActivateGroupReply {
                    allow,
                    transition: spec(transition)?,
                })
            }
        })
    }
}

impl From<Vec<Command>> for pb::Commands {
    fn from(commands: Vec<Command>) -> Self {
        Self {
            commands: commands.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<WindowAction> for pb::WindowAction {
    fn from(action: WindowAction) -> Self {
        let kind = match action {
            WindowAction::Close => window_action::Kind::Close(pb::Empty {}),
            WindowAction::Raise => window_action::Kind::Raise(pb::Empty {}),
            WindowAction::Lower => window_action::Kind::Lower(pb::Empty {}),
            WindowAction::SetState(state) => {
                window_action::Kind::SetState(pb::WindowState::from(state) as i32)
            }
            WindowAction::SetMinimized(minimized) => window_action::Kind::SetMinimized(minimized),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::WindowAction> for WindowAction {
    type Error = WireError;

    fn try_from(pb::WindowAction { kind }: pb::WindowAction) -> Result<Self, WireError> {
        Ok(match required(kind, "WindowAction.kind")? {
            window_action::Kind::Close(pb::Empty {}) => Self::Close,
            window_action::Kind::Raise(pb::Empty {}) => Self::Raise,
            window_action::Kind::Lower(pb::Empty {}) => Self::Lower,
            window_action::Kind::SetState(value) => {
                Self::SetState(window_state(value, "WindowAction.set_state")?)
            }
            window_action::Kind::SetMinimized(minimized) => Self::SetMinimized(minimized),
        })
    }
}

impl From<BindingAction> for pb::BindingAction {
    fn from(action: BindingAction) -> Self {
        let kind = match action {
            BindingAction::Focused(action) => binding_action::Kind::Focused(action.into()),
            BindingAction::Callback(callback) => binding_action::Kind::Callback(callback.into()),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::BindingAction> for BindingAction {
    type Error = WireError;

    fn try_from(pb::BindingAction { kind }: pb::BindingAction) -> Result<Self, WireError> {
        Ok(match required(kind, "BindingAction.kind")? {
            binding_action::Kind::Focused(action) => Self::Focused(action.try_into()?),
            binding_action::Kind::Callback(callback) => Self::Callback(callback.into()),
        })
    }
}

impl From<BindingDecl> for pb::BindingDecl {
    fn from(
        BindingDecl {
            spec,
            action,
            flags,
        }: BindingDecl,
    ) -> Self {
        Self {
            spec,
            action: Some(action.into()),
            flags: Some(flags.into()),
        }
    }
}

impl TryFrom<pb::BindingDecl> for BindingDecl {
    type Error = WireError;

    /// Absent flags are none (a host that knows no flags sends none).
    fn try_from(
        pb::BindingDecl {
            spec,
            action,
            flags,
        }: pb::BindingDecl,
    ) -> Result<Self, WireError> {
        Ok(Self {
            spec,
            action: required(action, "BindingDecl.action")?.try_into()?,
            flags: flags.map(Into::into).unwrap_or_default(),
        })
    }
}

impl From<Command> for pb::Command {
    fn from(command: Command) -> Self {
        let kind = match command {
            Command::Place {
                id,
                rect,
                transition,
            } => command::Kind::Place(pb::Place {
                id: Some(id.into()),
                rect: Some(rect.into()),
                transition: transition.map(Into::into),
            }),
            Command::Focus { id } => command::Kind::Focus(id.into()),
            Command::Raise { id } => command::Kind::Raise(id.into()),
            Command::Lower { id } => command::Kind::Lower(id.into()),
            Command::SetVisible { id, visible } => command::Kind::SetVisible(pb::SetVisible {
                id: Some(id.into()),
                visible,
            }),
            Command::SetState {
                id,
                state,
                transition,
            } => command::Kind::SetState(pb::SetState {
                id: Some(id.into()),
                state: pb::WindowState::from(state) as i32,
                transition: transition.map(Into::into),
            }),
            Command::SetMinimized {
                id,
                minimized,
                transition,
            } => command::Kind::SetMinimized(pb::SetMinimized {
                id: Some(id.into()),
                minimized,
                transition: transition.map(Into::into),
            }),
            Command::Close { id } => command::Kind::Close(id.into()),
            Command::CancelInteractive { id } => command::Kind::CancelInteractive(id.into()),
            Command::Spawn { argv } => command::Kind::Spawn(pb::Spawn { argv }),
            Command::SetBindings(bindings) => command::Kind::SetBindings(pb::SetBindings {
                bindings: bindings.into_iter().map(Into::into).collect(),
            }),
            Command::SetTag { id, tag } => command::Kind::SetTag(pb::SetTag {
                id: Some(id.into()),
                tag,
            }),
            Command::ResetDeclarations => command::Kind::ResetDeclarations(pb::Empty {}),
            Command::SetAnimationRules(rules) => {
                command::Kind::SetAnimationRules(pb::SetAnimationRules {
                    rules: rules.into_iter().map(Into::into).collect(),
                })
            }
            Command::DeclareSnapZones(zones) => {
                command::Kind::DeclareSnapZones(pb::DeclareSnapZones {
                    zones: zones.into_iter().map(Into::into).collect(),
                })
            }
            Command::DeclareGroups(groups) => command::Kind::DeclareGroups(pb::DeclareGroups {
                groups: groups.into_iter().map(Into::into).collect(),
            }),
            Command::SetGroup { id, group } => command::Kind::SetGroup(pb::SetGroup {
                id: Some(id.into()),
                group: group.map(Into::into),
            }),
            Command::ActivateGroup {
                output,
                group,
                transition,
            } => command::Kind::ActivateGroup(pb::ActivateGroup {
                output: Some(output.into()),
                group: Some(group.into()),
                transition: transition.map(Into::into),
            }),
            Command::UiDeclare(declare) => command::Kind::UiDeclare((*declare).into()),
            Command::UiPatch(patch) => command::Kind::UiPatch(patch.into()),
            Command::DeclareCursor(cursor) => command::Kind::DeclareCursor((*cursor).into()),
            Command::DeclareEffect(effect) => command::Kind::DeclareEffect((*effect).into()),
            Command::DeclareSimulation(simulation) => {
                command::Kind::DeclareSimulation((*simulation).into())
            }
            Command::SetSimulationRules(rules) => command::Kind::SetSimulationRules(rules.into()),
            Command::DeclareOverview(overview) => {
                command::Kind::DeclareOverview((*overview).into())
            }
            Command::WarpCursor(at) => command::Kind::WarpCursor(at.into()),
            Command::SetTiled { id, edges } => command::Kind::SetTiled(pb::SetTiled {
                id: Some(id.into()),
                edges: tiled_edges(edges),
            }),
            Command::ShowOverlay(show) => command::Kind::ShowOverlay((*show).into()),
            Command::Overview(answer) => command::Kind::Overview(answer.into()),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::Command> for Command {
    type Error = WireError;

    fn try_from(pb::Command { kind }: pb::Command) -> Result<Self, WireError> {
        Ok(match required(kind, "Command.kind")? {
            command::Kind::Place(pb::Place {
                id,
                rect,
                transition,
            }) => Self::Place {
                id: required(id, "Place.id")?.into(),
                rect: required(rect, "Place.rect")?.into(),
                transition: spec(transition)?,
            },
            command::Kind::Focus(id) => Self::Focus { id: id.into() },
            command::Kind::Raise(id) => Self::Raise { id: id.into() },
            command::Kind::Lower(id) => Self::Lower { id: id.into() },
            command::Kind::SetVisible(pb::SetVisible { id, visible }) => Self::SetVisible {
                id: required(id, "SetVisible.id")?.into(),
                visible,
            },
            command::Kind::SetState(pb::SetState {
                id,
                state,
                transition,
            }) => Self::SetState {
                id: required(id, "SetState.id")?.into(),
                state: window_state(state, "SetState.state")?,
                transition: spec(transition)?,
            },
            command::Kind::SetMinimized(pb::SetMinimized {
                id,
                minimized,
                transition,
            }) => Self::SetMinimized {
                id: required(id, "SetMinimized.id")?.into(),
                minimized,
                transition: spec(transition)?,
            },
            command::Kind::Close(id) => Self::Close { id: id.into() },
            command::Kind::CancelInteractive(id) => Self::CancelInteractive { id: id.into() },
            command::Kind::Spawn(pb::Spawn { argv }) => Self::Spawn { argv },
            command::Kind::SetBindings(pb::SetBindings { bindings }) => {
                Self::SetBindings(each(bindings)?)
            }
            command::Kind::SetTag(pb::SetTag { id, tag }) => Self::SetTag {
                id: required(id, "SetTag.id")?.into(),
                tag,
            },
            command::Kind::ResetDeclarations(pb::Empty {}) => Self::ResetDeclarations,
            command::Kind::SetAnimationRules(pb::SetAnimationRules { rules }) => {
                Self::SetAnimationRules(each(rules)?)
            }
            command::Kind::DeclareSnapZones(pb::DeclareSnapZones { zones }) => {
                Self::DeclareSnapZones(each(zones)?)
            }
            command::Kind::DeclareGroups(pb::DeclareGroups { groups }) => {
                Self::DeclareGroups(each(groups)?)
            }
            command::Kind::SetGroup(pb::SetGroup { id, group }) => Self::SetGroup {
                id: required(id, "SetGroup.id")?.into(),
                group: group.map(Into::into),
            },
            command::Kind::ActivateGroup(pb::ActivateGroup {
                output,
                group,
                transition,
            }) => Self::ActivateGroup {
                output: required(output, "ActivateGroup.output")?.into(),
                group: required(group, "ActivateGroup.group")?.into(),
                transition: spec(transition)?,
            },
            command::Kind::UiDeclare(declare) => Self::UiDeclare(Box::new(declare.try_into()?)),
            command::Kind::UiPatch(patch) => Self::UiPatch(patch.try_into()?),
            command::Kind::DeclareCursor(cursor) => {
                Self::DeclareCursor(Box::new(cursor.try_into()?))
            }
            command::Kind::DeclareEffect(effect) => {
                Self::DeclareEffect(Box::new(effect.try_into()?))
            }
            command::Kind::DeclareSimulation(simulation) => {
                Self::DeclareSimulation(Box::new(simulation.try_into()?))
            }
            command::Kind::SetSimulationRules(rules) => Self::SetSimulationRules(rules.try_into()?),
            command::Kind::DeclareOverview(overview) => {
                Self::DeclareOverview(Box::new(overview.try_into()?))
            }
            command::Kind::WarpCursor(at) => Self::WarpCursor(at.into()),
            command::Kind::SetTiled(pb::SetTiled { id, edges }) => Self::SetTiled {
                id: required(id, "SetTiled.id")?.into(),
                edges: edges.map(Into::into).unwrap_or_default(),
            },
            command::Kind::ShowOverlay(show) => Self::ShowOverlay(Box::new(show.try_into()?)),
            command::Kind::Overview(answer) => Self::Overview(answer.try_into()?),
        })
    }
}

// --- The session's envelopes. ---

impl From<ToPolicy> for pb::ToPolicy {
    fn from(msg: ToPolicy) -> Self {
        let msg = match msg {
            ToPolicy::Welcome {
                protocol_version,
                ui_limits,
                declaration_limits,
            } => to_policy::Msg::Welcome(pb::Welcome {
                protocol_version,
                ui_limits: ui_limits.map(|UiLimits { max_nodes }| pb::UiLimits { max_nodes }),
                declaration_limits: declaration_limits.map(Into::into),
            }),
            ToPolicy::Request(request) => to_policy::Msg::Request(request.into()),
            ToPolicy::Ping { nonce } => to_policy::Msg::Ping(pb::Ping { nonce }),
            ToPolicy::FullState(world) => to_policy::Msg::FullState(world.into()),
            ToPolicy::Event(event) => to_policy::Msg::Event(event.into()),
            ToPolicy::WorldDelta(delta) => to_policy::Msg::WorldDelta(delta.into()),
        };
        Self { msg: Some(msg) }
    }
}

impl TryFrom<pb::ToPolicy> for ToPolicy {
    type Error = WireError;

    fn try_from(pb::ToPolicy { msg }: pb::ToPolicy) -> Result<Self, WireError> {
        Ok(match required(msg, "ToPolicy.msg")? {
            to_policy::Msg::Welcome(pb::Welcome {
                protocol_version,
                ui_limits,
                declaration_limits,
            }) => Self::Welcome {
                protocol_version,
                ui_limits: ui_limits.map(|pb::UiLimits { max_nodes }| UiLimits { max_nodes }),
                declaration_limits: declaration_limits.map(Into::into),
            },
            to_policy::Msg::Request(request) => Self::Request(request.try_into()?),
            to_policy::Msg::Ping(pb::Ping { nonce }) => Self::Ping { nonce },
            to_policy::Msg::FullState(world) => Self::FullState(world.try_into()?),
            to_policy::Msg::Event(event) => Self::Event(event.try_into()?),
            to_policy::Msg::WorldDelta(delta) => Self::WorldDelta(delta.try_into()?),
        })
    }
}

impl From<FromPolicy> for pb::FromPolicy {
    fn from(msg: FromPolicy) -> Self {
        let msg = match msg {
            FromPolicy::Hello(Hello {
                protocol_version,
                host_name,
                min_version,
            }) => from_policy::Msg::Hello(pb::Hello {
                protocol_version,
                host_name,
                min_version,
            }),
            FromPolicy::Answer(Answer { seq, reply, along }) => {
                from_policy::Msg::Answer(pb::Answer {
                    seq,
                    reply: Some(reply.into()),
                    // None go as no Commands: what a version 1 host sends.
                    along: (!along.is_empty()).then(|| along.into()),
                })
            }
            FromPolicy::Pong { nonce } => from_policy::Msg::Pong(pb::Pong { nonce }),
            FromPolicy::Commands(commands) => from_policy::Msg::Commands(commands.into()),
            FromPolicy::Resync => from_policy::Msg::Resync(pb::Empty {}),
            FromPolicy::DeclareImage(image) => from_policy::Msg::DeclareImage(image.into()),
            FromPolicy::DeclareShader(shader) => from_policy::Msg::DeclareShader(shader.into()),
        };
        Self { msg: Some(msg) }
    }
}

impl TryFrom<pb::FromPolicy> for FromPolicy {
    type Error = WireError;

    fn try_from(pb::FromPolicy { msg }: pb::FromPolicy) -> Result<Self, WireError> {
        Ok(match required(msg, "FromPolicy.msg")? {
            from_policy::Msg::Hello(pb::Hello {
                protocol_version,
                host_name,
                min_version,
            }) => Self::Hello(Hello {
                protocol_version,
                host_name,
                min_version,
            }),
            from_policy::Msg::Answer(pb::Answer { seq, reply, along }) => Self::Answer(Answer {
                seq,
                reply: required(reply, "Answer.reply")?.try_into()?,
                along: match along {
                    Some(pb::Commands { commands }) => each(commands)?,
                    None => Vec::new(),
                },
            }),
            from_policy::Msg::Pong(pb::Pong { nonce }) => Self::Pong { nonce },
            from_policy::Msg::Commands(pb::Commands { commands }) => {
                Self::Commands(each(commands)?)
            }
            from_policy::Msg::Resync(pb::Empty {}) => Self::Resync,
            from_policy::Msg::DeclareImage(image) => Self::DeclareImage(image.into()),
            from_policy::Msg::DeclareShader(shader) => Self::DeclareShader(shader.into()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::pb;
    use crate::contract::{Command, PolicyWindowId, TiledEdges};

    /// Absent edges and a message of no edge both read as none, and none is sent absent.
    #[test]
    fn absent_tiled_edges_are_none() {
        let id = Some(pb::PolicyWindowId {
            index: 3,
            generation: 1,
        });
        for edges in [None, Some(pb::TiledEdges::default())] {
            let wire = pb::Command {
                kind: Some(pb::command::Kind::SetTiled(pb::SetTiled { id, edges })),
            };
            let command = Command::try_from(wire).unwrap();
            assert_eq!(
                command,
                Command::SetTiled {
                    id: PolicyWindowId {
                        index: 3,
                        generation: 1
                    },
                    edges: TiledEdges::NONE,
                }
            );
            assert_eq!(
                pb::Command::from(command).kind,
                Some(pb::command::Kind::SetTiled(pb::SetTiled {
                    id,
                    edges: None
                }))
            );
        }
    }
}
