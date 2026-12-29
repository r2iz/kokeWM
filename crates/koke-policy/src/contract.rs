// SPDX-License-Identifier: GPL-3.0-or-later
//! The data of the policy contract: the same shape as `proto/kokewm/policy/v1/policy.proto`,
//! message for message and field for field (the wire module converts between the two
//! without `..`, so that a field added on one side alone fails to compile).
//!
//! Positions and sizes are global logical pixels (f64), the space kokeWM places windows
//! in. The ids kokeWM gives (windows, outputs) are never reused while kokeWM runs; the ids a
//! policy gives (callbacks, groups, snap zones, cursors, UI nodes) are that policy's.
//!
//! The contract grows by versions (ADR-022 decision 2): what version 2 (M4), version 3 (M6),
//! version 4 (M7), version 5 (M8) and the versions after it added says so, and [`Command::version`], [`RequestKind::version`],
//! [`Event::version`] and [`FromPolicy::version`] tell which version a message needs.

mod animation;
mod cursor;
mod delta;
mod effect;
mod groups;
mod image;
mod limits;
mod overlay;
mod overview;
mod shader;
mod simulation;
mod snap;
mod toplevel;
pub mod ui;

pub use animation::{
    AnimationRule, AnimationSpec, AnimationTrigger, CubicBezier, Curve, Effect, EffectParams,
    SlideParams, Spring, SqueezimizeParams, WindowMatch, WindowRole, ZoomParams,
};
pub use cursor::{
    CursorDecl, CursorForm, CursorId, CursorLive, CursorLook, CursorScope, DeclareCursor, UiNodeRef,
};
pub use delta::WorldDelta;
pub use effect::{
    DeclareEffect, EffectAtom, EffectBinding, EffectBody, EffectCase, EffectChannel, EffectId,
    EffectInput, EffectKind, EffectLook, EffectMotion, EffectOutput, EffectPrecision, EffectSecond,
    EffectSegment, EffectShader, EffectSymbol, EffectValue, FrameSymbol, IrProgram, IrSymbol,
};
pub use groups::{ActivateGroupReply, GridCell, GroupDecl, GroupId, GroupSwitchCause};
pub use image::DeclareImage;
pub use limits::DeclarationLimits;
pub use overlay::{Overlay, OverlayAnchor, OverlayId, PolicyMessage, ShowOverlay};
pub use overview::{
    DeclareOverview, OverviewAction, OverviewBody, OverviewClosing, OverviewCommand,
    OverviewCommandKind, OverviewCustom, OverviewDrag, OverviewEntry, OverviewInput,
    OverviewModeId, OverviewNode, OverviewOpener, OverviewPaging, OverviewPointerEntry,
    OverviewSend, OverviewSendTarget, OverviewSendWindow, OverviewSnap, OverviewSource,
    OverviewSymbol, OverviewTrigger, OverviewValue, OverviewView, OverviewWheel,
};
pub use shader::{DeclareShader, ShaderKind, ShaderRejected, ShaderRejection};
pub use simulation::{
    DeclareSimulation, SimulationBody, SimulationChoice, SimulationId, SimulationMesh,
    SimulationRule, SimulationSymbol,
};
pub use snap::{FractionRect, SnapEdge, SnapResult, SnapTrigger, SnapZone, SnapZoneId};
pub use toplevel::{FullscreenAction, ToplevelAction, ToplevelRequest};
pub use ui::{UiDeclare, UiEvent, UiLimits, UiPatch, UiSlotId, UiStateNotice};

/// Identifies one window. A closed window's id never names another window.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PolicyWindowId {
    /// The window's slot.
    pub index: u32,
    /// How many windows held the slot before this one.
    pub generation: u32,
}

/// Identifies one output while it is connected; a reconnected monitor gets a new id (its
/// [`HeadIdentity`] stays the same).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PolicyOutputId(pub u32);

/// Identifies a binding callback that the policy declared.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CallbackId(pub u32);

/// A rectangle in global logical pixels.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Rect {
    /// The left edge.
    pub x: f64,
    /// The top edge.
    pub y: f64,
    /// Not negative.
    pub width: f64,
    /// Not negative.
    pub height: f64,
}

/// A point in global logical pixels.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Point {
    /// Rightwards.
    pub x: f64,
    /// Downwards.
    pub y: f64,
}

/// A size in logical pixels.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Size {
    /// Not negative.
    pub width: f64,
    /// Not negative.
    pub height: f64,
}

/// Which monitor an output is, the same across reconnections: from its EDID, or its
/// connector when the EDID has no serial.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HeadIdentity {
    /// The manufacturer.
    pub make: String,
    /// The model (the EDID's monitor name, or its product code).
    pub model: String,
    /// The serial; empty if the EDID has none.
    pub serial: String,
    /// The connector, such as `DP-2`.
    pub connector: String,
}

impl HeadIdentity {
    /// Whether it is no monitor but an output kokeWM made for a share of the screen, which
    /// nobody sees but those the screen is shared with: nothing goes there unasked.
    pub fn is_virtual(&self) -> bool {
        self.make == "kokeWM" && self.model == "Virtual"
    }

    /// Whether `other` is the same monitor: the same make and model, and the same serial
    /// when either has one (on any connector), else the same connector. Any non-empty serial
    /// counts, a placeholder one too.
    pub fn is_same_monitor(&self, other: &Self) -> bool {
        let product = self.make == other.make && self.model == other.model;
        if self.serial.is_empty() && other.serial.is_empty() {
            product && self.connector == other.connector
        } else {
            product && self.serial == other.serial
        }
    }
}

/// One output that shows windows.
#[derive(Clone, Debug, PartialEq)]
pub struct OutputInfo {
    /// The output.
    pub id: PolicyOutputId,
    /// Which monitor it is.
    pub identity: HeadIdentity,
    /// Where it is.
    pub rect: Rect,
    /// The part of `rect` that windows may use (without the panels' exclusive zones).
    pub usable: Rect,
    /// Its scale.
    pub scale: f64,
    /// Whether it shows anything (false while it is powered off).
    pub powered: bool,
    /// The group it shows; `None`: no group is declared for it. Version 2.
    pub active_group: Option<GroupId>,
}

/// The size mode of a window.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum WindowState {
    /// Its own size.
    Normal,
    /// The usable area of its output.
    Maximized,
    /// The whole of its output, above the panels.
    Fullscreen,
}

/// Where a window was before its output went away. kokeWM keeps it until the window is
/// placed onto that monitor again, or onto another output than the one it was on (the user
/// moved it to another monitor), or closes ([`Home::kept_by_place`]; since 2026-11-18, the
/// user's answers U1 and Q2: before, any `Place` dropped it).
#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    /// The monitor it was on.
    pub head: HeadIdentity,
    /// Where it goes back to: while the monitor is connected, its place on the monitor as
    /// the monitor is now, at the window's state now (the usable area maximized, the whole
    /// output fullscreen, else as far from the monitor's corner, inside its usable area);
    /// while the monitor is away, where it was when the monitor went. The two are the same
    /// when the monitor and the state are as they were (since 2026-11-18, the user's U2).
    pub rect: Rect,
}

impl Home {
    /// Whether a window on output `now` keeps this home when a `Place` moves it from `from` to
    /// `to` among `outputs` (the output a window is on for its home is the one it overlaps more
    /// than any other: none when two overlap it equally, unlike [`crate::groups::output_of`]'s
    /// tie).
    /// It does not when it lands on its home's monitor, nor when it lands on another output
    /// than the one it was on; it does when it stays on its output, or lands on none, or
    /// comes from none.
    pub fn kept_by_place(
        &self,
        now: Option<PolicyOutputId>,
        from: &Rect,
        to: &Rect,
        outputs: &[OutputInfo],
    ) -> bool {
        let output = |rect: &Rect| {
            let id = crate::groups::sole_output_of(rect, now, outputs)?;
            outputs.iter().find(|o| o.id == id)
        };
        let Some(on) = output(to) else {
            return true;
        };
        !on.identity.is_same_monitor(&self.head) && output(from).is_none_or(|was| was.id == on.id)
    }
}

/// One window.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowInfo {
    /// The window.
    pub id: PolicyWindowId,
    /// The client's app id.
    pub app_id: String,
    /// The title.
    pub title: String,
    /// Where its frame is: its geometry, with the decoration around it when kokeWM draws
    /// one. Every window rectangle of the contract is a frame.
    pub rect: Rect,
    /// The output it is mostly on, if any.
    pub output: Option<PolicyOutputId>,
    /// Its size mode.
    pub state: WindowState,
    /// Minimized (by its client or the user); shown again by the policy.
    pub minimized: bool,
    /// Hidden by the policy (another workspace, say).
    pub hidden_by_policy: bool,
    /// The window it is a dialog of.
    pub parent: Option<PolicyWindowId>,
    /// Where it was before kokeWM moved it off a disconnected output, until it is placed
    /// back onto that monitor or onto another output ([`Home`]).
    pub home: Option<Home>,
    /// The policy's tag of it ([`Command::SetTag`]), empty if none: kokeWM keeps it with the
    /// window for the window's life, across the policy's restarts and its own answers in the
    /// policy's stead, and reads nothing into it.
    pub tag: String,
    /// Its group; `None`: none (it shows with every group of its output). Version 2.
    pub group: Option<GroupId>,
    /// Its client says it is a modal dialog of `parent` (xdg-dialog-v1); false without a
    /// parent. Version 7, as the two below: a session of a lower version is not sent them
    /// ([`crate::tier::outgoing`]).
    pub modal: bool,
    /// What its client calls this toplevel among its own (xdg-toplevel-tag-v1), untranslated;
    /// empty: it said nothing. Not `tag`, which is the policy's.
    pub toplevel_tag: String,
    /// The same for a person to read, translated by the client; empty: it said nothing.
    pub toplevel_description: String,
}

/// What holds the keyboard.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OwnerKind {
    /// Nothing.
    None,
    /// The focused window.
    Window,
    /// A popup's grab.
    Popup,
    /// A panel or launcher that took the keyboard.
    Layer,
    /// The lock screen.
    Lock,
}

/// Everything the policy may know, as it is now.
#[derive(Clone, Debug, PartialEq)]
pub struct World {
    /// Increases with every change.
    pub serial: u64,
    /// The outputs that show windows.
    pub outputs: Vec<OutputInfo>,
    /// The mapped windows, in the order of their ids.
    pub windows: Vec<WindowInfo>,
    /// The mapped windows, front to back. A dialog is always right in front of its parent,
    /// with the parent's other dialogs (see [`Command::Raise`]).
    pub stack: Vec<PolicyWindowId>,
    /// The window the policy focused, if any.
    pub window_focus: Option<PolicyWindowId>,
    /// What holds the keyboard (the focused window unless a popup, panel or lock took it).
    pub keyboard_owner_kind: OwnerKind,
    /// Where the pointer is: in version 1 only (deprecated on the wire). From version 2 the
    /// requests and events that need it carry it.
    pub pointer: Option<Point>,
    /// The groups the policy declared, in its order. Version 2.
    pub groups: Vec<GroupDecl>,
}

/// Why a window changed.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ChangeReason {
    /// Its client asked.
    Client,
    /// A policy command.
    Policy,
    /// The user moved or resized it.
    Interactive,
    /// Its output went away and kokeWM moved it onto another.
    Rehomed,
}

/// Which edges an interactive resize moves.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ResizeEdges {
    /// The top edge.
    pub top: bool,
    /// The bottom edge.
    pub bottom: bool,
    /// The left edge.
    pub left: bool,
    /// The right edge.
    pub right: bool,
}

/// The edges of a window that touch a neighbour or the edge of its area (xdg-shell's
/// `tiled_*` states): its client draws them without shadows or rounded corners, and takes the
/// size it is configured with as it is. The default is none. Version 6.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct TiledEdges {
    /// The top edge.
    pub top: bool,
    /// The bottom edge.
    pub bottom: bool,
    /// The left edge.
    pub left: bool,
    /// The right edge.
    pub right: bool,
}

impl TiledEdges {
    /// No edge.
    pub const NONE: Self = Self {
        top: false,
        bottom: false,
        left: false,
        right: false,
    };

    /// Every edge.
    pub const ALL: Self = Self {
        top: true,
        bottom: true,
        left: true,
        right: true,
    };

    /// Whether no edge is tiled.
    pub fn is_none(self) -> bool {
        self == Self::NONE
    }
}

/// What an interactive operation does.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum InteractiveKind {
    /// Moves the window.
    Move,
    /// Resizes the window at these edges.
    Resize(ResizeEdges),
}

/// A change of the session.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SessionEvent {
    /// The screen is locked; focus commands wait for the unlock.
    Locked,
    /// The screen is unlocked.
    Unlocked,
}

/// Why kokeWM took no binding of a declaration ([`BindingDecl`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BindingRefusal {
    /// Its keys cannot be read: an unknown key or modifier, or modifiers alone.
    Unreadable,
    /// Its keys are one of kokeWM's fixed emergency combinations.
    Emergency,
    /// The configuration binds its keys (the configuration's bindings win).
    Configured,
    /// An earlier declaration of the policy binds the same keys (written another way).
    Duplicate,
    /// Its key is the input method's (Zenkaku_Hankaku, Henkan…), which a policy never binds.
    InputMethodKey,
}

/// A declaration of the policy that kokeWM did not bind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefusedBinding {
    /// The keys, as declared.
    pub spec: String,
    /// Why.
    pub reason: BindingRefusal,
    /// kokeWM's words for why, for the log.
    pub detail: String,
}

/// Which declaration kokeWM refused part of.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DeclarationKind {
    /// [`Command::SetAnimationRules`].
    AnimationRule,
    /// [`Command::DeclareSnapZones`].
    SnapZone,
    /// [`Command::DeclareGroups`].
    Group,
    /// [`FromPolicy::DeclareImage`]. Version 3.
    Image,
    /// [`Command::UiDeclare`] and [`Command::UiPatch`]. Version 3.
    Ui,
    /// [`Command::DeclareCursor`]. Version 3.
    Cursor,
    /// [`Command::DeclareEffect`]. Version 4.
    Effect,
    /// [`Command::DeclareSimulation`]. Version 4.
    Simulation,
    /// [`Command::SetSimulationRules`]. Version 4.
    SimulationRule,
    /// [`Command::DeclareOverview`]. Version 4.
    Overview,
    /// [`FromPolicy::DeclareShader`]. Version 4.
    Shader,
    /// [`Command::ShowOverlay`]. Version 8.
    Overlay,
}

impl DeclarationKind {
    /// The version of the contract that has this kind: a session of a lower version is not
    /// told of its refusals.
    pub fn version(self) -> u32 {
        match self {
            Self::AnimationRule | Self::SnapZone | Self::Group => 2,
            Self::Image | Self::Ui | Self::Cursor => 3,
            Self::Effect
            | Self::Simulation
            | Self::SimulationRule
            | Self::Overview
            | Self::Shader => 4,
            Self::Overlay => 8,
        }
    }
}

/// Why kokeWM refused a declaration of version 3 or later.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DeclarationRefusal {
    /// Past a cap, or against the UI's rules: the detail says which.
    Invalid,
    /// It would take kokeWM past its whole budget of declarations: the detail says which.
    Budget,
    /// It names an image kokeWM does not hold ([`RefusedDeclaration::image`]).
    UnknownImage,
    /// A slot's patch for another declaration of the slot than its current one
    /// ([`RefusedDeclaration::slot`]): the host declares the slot again.
    Stale,
    /// It names an effect kokeWM does not hold ([`RefusedDeclaration::declared_id`]).
    /// Version 4.
    UnknownEffect,
    /// It names a shader kokeWM has not been sent on this connection
    /// ([`RefusedDeclaration::shader`]; a shader being checked is known). Version 4.
    UnknownShader,
}

impl DeclarationRefusal {
    /// The version of the contract that has this reason.
    pub fn version(self) -> u32 {
        match self {
            Self::Invalid | Self::Budget | Self::UnknownImage | Self::Stale => 3,
            Self::UnknownEffect | Self::UnknownShader => 4,
        }
    }
}

/// A part of a declaration that kokeWM refused.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RefusedDeclaration {
    /// Which declaration.
    pub kind: DeclarationKind,
    /// Its place in the declaration's list; for a UI command, its place in its batch; for a
    /// [`DeclareImage`], 0.
    pub index: u32,
    /// kokeWM's words for why, for the log.
    pub detail: String,
    /// Why, for the host to act on; `None`: version 2 (the detail alone). Version 3.
    pub reason: Option<DeclarationRefusal>,
    /// The key of the unknown image ([`DeclarationRefusal::UnknownImage`]); empty
    /// otherwise. Version 3.
    pub image: Vec<u8>,
    /// The slot of a refused UI command; `None`: no UI command. Version 3.
    pub slot: Option<UiSlotId>,
    /// The id of a refused declaration of version 4 that has one, or of the unknown effect
    /// ([`DeclarationRefusal::UnknownEffect`]); `None`: none. Version 4.
    pub declared_id: Option<u32>,
    /// The key of a refused [`DeclareShader`] (kind [`DeclarationKind::Shader`]) or of the
    /// unknown shader ([`DeclarationRefusal::UnknownShader`]); empty otherwise. Version 4.
    pub shader: Vec<u8>,
}

/// What happened, after `World` shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A window mapped.
    WindowMapped(WindowInfo),
    /// A window unmapped or closed.
    WindowUnmapped(PolicyWindowId),
    /// A window changed.
    WindowChanged {
        /// The window as it is now.
        info: WindowInfo,
        /// Why.
        reason: ChangeReason,
        /// The zone a move's drop snapped it to (reason `Interactive`); `None`: none.
        /// Version 2.
        snap_zone: Option<SnapZoneId>,
        /// The overview mode whose send moved it to another group or place (reason
        /// `Interactive`); `None`: no send. Version 5: a session of a lower version is not
        /// sent it ([`crate::tier::outgoing`]).
        overview: Option<OverviewModeId>,
    },
    /// A window's client took a new size: it shows `rect` now.
    GeometryTaken {
        /// The window.
        id: PolicyWindowId,
        /// Where its frame is.
        rect: Rect,
    },
    /// The window focus changed.
    FocusChanged(Option<PolicyWindowId>),
    /// Outputs were added, removed or changed: these are the outputs now.
    OutputsChanged(Vec<OutputInfo>),
    /// The user started moving or resizing a window (kokeWM follows the pointer).
    InteractiveStarted {
        /// The window.
        id: PolicyWindowId,
        /// What the operation does.
        kind: InteractiveKind,
        /// Where the pointer is: version 2 (`None` in version 1).
        pointer: Option<Point>,
    },
    /// Every modifier is released (an Alt+Tab cycle ends).
    ModifiersReleased,
    /// The session changed.
    Session(SessionEvent),
    /// kokeWM read the policy's declarations (after its `SetBindings`, and again when the
    /// configuration's bindings change) and refused these; it bound the others. Empty when
    /// it bound them all.
    BindingsRefused(Vec<RefusedBinding>),
    /// kokeWM read a declaration of the policy and refused these parts of it (it took the
    /// others). Version 2.
    DeclarationsRefused(Vec<RefusedDeclaration>),
    /// kokeWM dropped the answer to request `seq` and the commands along with it (it came
    /// late, was of another kind, or an activation its own rules held off). Version 2.
    AnswerDropped {
        /// The request's `seq`.
        seq: u64,
    },
    /// kokeWM no longer holds these images (by their keys): the host sends them again before
    /// it uses them. Version 3.
    ImagesEvicted {
        /// The images' keys.
        keys: Vec<Vec<u8>>,
    },
    /// A click on a custom node of a decoration. Version 3.
    Ui(UiEvent),
    /// A window's rebuild inputs, when it starts to use a slot that asks for rebuilds and
    /// when they change. Version 3.
    UiState(UiStateNotice),
    /// A Custom action of an open overview mode. Version 4.
    OverviewCustom(OverviewCustom),
    /// kokeWM's checks refused a shader the host declared. Version 4.
    ShaderRejected(ShaderRejected),
    /// The window under the pointer is another, or kokeWM tells it again ([`HoverCause`]).
    /// Nothing is told while the pointer is held (a button down, a move or resize, a popup
    /// grab). Version 5: a session of a lower version is not sent it
    /// ([`crate::tier::outgoing`]).
    PointerHover {
        /// The window (its surfaces, popups and decoration); `None`: no window (the desktop,
        /// a layer surface, the lock, a mode that owns the pointer, outside the outputs).
        window: Option<PolicyWindowId>,
        /// Why kokeWM tells it.
        cause: HoverCause,
        /// Where the pointer is.
        pointer: Point,
    },
    /// A client rang the bell for the window (`None`: it named no surface, or one of no mapped
    /// window): at most one ring of a client in 500 ms is told. Version 7: a session of a
    /// lower version is not sent it ([`crate::tier::outgoing`]).
    Bell(Option<PolicyWindowId>),
    /// The user sent the policy a message, within the bounds of [`crate::message`]. Version 8: a
    /// session of a lower version is not sent it ([`crate::tier::outgoing`]).
    Message(PolicyMessage),
}

impl Event {
    /// The version of the contract that has this event: a session of a lower version is
    /// not told it.
    pub fn version(&self) -> u32 {
        match self {
            Self::WindowMapped(_)
            | Self::WindowUnmapped(_)
            | Self::WindowChanged { .. }
            | Self::GeometryTaken { .. }
            | Self::FocusChanged(_)
            | Self::OutputsChanged(_)
            | Self::InteractiveStarted { .. }
            | Self::ModifiersReleased
            | Self::Session(_)
            | Self::BindingsRefused(_) => 1,
            Self::DeclarationsRefused(_) | Self::AnswerDropped { .. } => 2,
            Self::ImagesEvicted { .. } | Self::Ui(_) | Self::UiState(_) => 3,
            Self::OverviewCustom(_) | Self::ShaderRejected(_) => 4,
            Self::PointerHover { .. } => 5,
            Self::Bell(_) => 7,
            Self::Message(_) => 8,
        }
    }
}

/// Why kokeWM told an [`Event::PointerHover`]. Version 5.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum HoverCause {
    /// The pointer moved onto another window than the last one told, or off every window.
    Motion,
    /// The window under a still pointer is another than the last one told (the scene changed
    /// under it), or a hold or policy warp ended over another window; and after each welcome and each time
    /// the user gives the policy back, the window under the pointer, even the same one or none.
    Scene,
    /// The pointer moved within the window last told, which does not have the window focus:
    /// told only for the first motion after a change of the focus or a [`HoverCause::Scene`]
    /// notice.
    MotionUnfocused,
}

/// What a client tells about a window that is about to map.
#[derive(Clone, Debug, PartialEq)]
pub struct ManageHints {
    /// The client's app id.
    pub app_id: String,
    /// The title.
    pub title: String,
    /// The window it is a dialog of.
    pub parent: Option<PolicyWindowId>,
    /// The size its client chose, if it chose one.
    pub size: Option<Size>,
    /// Its minimum size, if any.
    pub min_size: Option<Size>,
    /// Its maximum size, if any.
    pub max_size: Option<Size>,
    /// The size mode its client asked for before mapping.
    pub requested: WindowState,
    /// As [`WindowInfo::modal`]. Version 7.
    pub modal: bool,
    /// As [`WindowInfo::toplevel_tag`]. Version 7.
    pub toplevel_tag: String,
    /// As [`WindowInfo::toplevel_description`]. Version 7.
    pub toplevel_description: String,
}

/// Who asks for a window to be activated.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ActivationToken {
    /// The token was made by the client that held the keyboard.
    pub from_focused: bool,
    /// The token was made with the serial of a press (a pointer button going down; a touch
    /// point coming down, once kokeWM takes touch input) on a surface of the client that made
    /// it, on the token's seat, less than a token's lifetime (30 s) before, and that press was
    /// the seat's latest press or key: no other button or device key went down on that seat
    /// between the press and the token's making (a notification or a panel the user just
    /// clicked). Fixed when the token is made, as `from_focused` is. Version 5 (false in a
    /// lower one: [`crate::tier::outgoing`] clears it).
    pub from_press: bool,
}

/// Who asks to activate a window.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ActivationSource {
    /// A client, with its activation token.
    Client,
    /// The user picked the window in an overview (expo).
    Overview,
    /// The user picked the window with a switcher (Alt+Tab, Alt+Esc).
    Switcher,
}

/// What kokeWM waits for the policy to decide.
#[derive(Clone, Debug, PartialEq)]
pub enum RequestKind {
    /// Where a new window goes, before its first configure.
    Manage {
        /// The window.
        id: PolicyWindowId,
        /// What its client tells about it.
        hints: ManageHints,
        /// Where the pointer is: version 2 (`None` in version 1).
        pointer: Option<Point>,
    },
    /// A key bound to a policy callback was pressed; kokeWM holds the input that follows
    /// until the answer.
    Binding {
        /// The callback the binding declared.
        callback: CallbackId,
        /// Where the pointer is: version 2 (`None` in version 1).
        pointer: Option<Point>,
    },
    /// A client, or the user, asks for a window to be activated.
    Activate {
        /// The window.
        id: PolicyWindowId,
        /// The client's token: always in version 1; from version 2 only when `source` is
        /// [`ActivationSource::Client`].
        token: Option<ActivationToken>,
        /// Who asks: version 2 (`None` in version 1, where it is a client).
        source: Option<ActivationSource>,
        /// The declared overview mode the user picked the window in; `None`: not from one.
        /// Version 4.
        mode: Option<OverviewModeId>,
    },
    /// kokeWM asks whether an output may switch to a group (the user picked it in an
    /// overview, say). The commands along the answer apply first, then kokeWM checks the
    /// switch again. Version 2.
    ActivateGroup {
        /// The output.
        output: PolicyOutputId,
        /// The group.
        group: GroupId,
        /// Why kokeWM asks.
        cause: GroupSwitchCause,
        /// The declared overview mode the user picked the group in; `None`: not from one.
        /// Version 4.
        mode: Option<OverviewModeId>,
    },
    /// A taskbar asks to do something to a window; answered with [`Reply::Allow`] (100 ms;
    /// FloatingPolicy allows). Version 3.
    Toplevel(ToplevelRequest),
}

impl RequestKind {
    /// The version of the contract that has this request (ADR-022 decision 2): a session of
    /// a lower version is not asked it.
    pub fn version(&self) -> u32 {
        match self {
            Self::Manage { .. } | Self::Binding { .. } | Self::Activate { .. } => 1,
            Self::ActivateGroup { .. } => 2,
            Self::Toplevel(_) => 3,
        }
    }
}

/// A request and how long kokeWM waits for its answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// Increases with every request; the reply carries it back.
    pub seq: u64,
    /// How long kokeWM waits, from when it sent the request, before it applies its own
    /// answer instead.
    pub budget_ms: u32,
    /// What is asked.
    pub kind: RequestKind,
}

/// How a window is decorated.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DecorationMode {
    /// The client draws its decorations.
    Client,
    /// kokeWM draws them.
    Server,
}

/// Where a new window goes and how it starts.
#[derive(Clone, Debug, PartialEq)]
pub struct ManageReply {
    /// The left edge of its frame.
    pub x: f64,
    /// The top edge of its frame.
    pub y: f64,
    /// Its size; `None` keeps the size its client chooses.
    pub size: Option<Size>,
    /// Its size mode.
    pub state: WindowState,
    /// Whether it takes the focus.
    pub focus: bool,
    /// How it is decorated when its client states no wish: a client's wish wins, and a
    /// client that speaks no decoration protocol always decorates itself.
    pub decoration: DecorationMode,
    /// How it opens; `None`: not specified (kokeWM's rules of transitions go on to its
    /// configuration). Version 2.
    pub open: Option<AnimationSpec>,
    /// Its group; `None`: the group its output shows. Version 2.
    pub group: Option<GroupId>,
    /// The edges its initial configure says it is tiled at ([`Command::SetTiled`]).
    /// Version 6.
    pub tiled: TiledEdges,
}

/// The answer to a [`Request`].
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    /// For [`RequestKind::Manage`].
    Manage(ManageReply),
    /// For [`RequestKind::Binding`].
    Commands(Vec<Command>),
    /// For [`RequestKind::Activate`] and [`RequestKind::Toplevel`]: whether kokeWM does it.
    Allow(bool),
    /// For [`RequestKind::ActivateGroup`]. Version 2.
    ActivateGroup(ActivateGroupReply),
}

/// What a binding does to the focused window, at once, without asking the policy.
#[derive(Clone, Debug, PartialEq)]
pub enum WindowAction {
    /// Asks it to close.
    Close,
    /// Puts it in front, with its family (as [`Command::Raise`]).
    Raise,
    /// Puts it at the back (as [`Command::Lower`]).
    Lower,
    /// Sets its size mode (as [`Command::SetState`]: normal on a fullscreen window is the
    /// mode it had before).
    SetState(WindowState),
    /// Minimizes or restores it.
    SetMinimized(bool),
}

/// What a binding does.
#[derive(Clone, Debug, PartialEq)]
pub enum BindingAction {
    /// An action on the focused window.
    Focused(WindowAction),
    /// A [`RequestKind::Binding`] request with this callback.
    Callback(CallbackId),
}

/// When a binding applies besides its keys being pressed; each is off by default.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct BindingFlags {
    /// It applies again while its keys are held, at the keyboard's repeat delay and rate.
    pub repeat: bool,
    /// It applies while the screen is locked too.
    pub when_locked: bool,
    /// It applies while a client inhibits the shortcuts too.
    pub when_inhibited: bool,
}

/// A key binding the policy declares.
#[derive(Clone, Debug, PartialEq)]
pub struct BindingDecl {
    /// The keys, such as `Mod+Shift+Return`.
    pub spec: String,
    /// What it does.
    pub action: BindingAction,
    /// When it applies besides its keys being pressed.
    pub flags: BindingFlags,
}

/// What the policy asks kokeWM to do. Every command is checked first: a command on an
/// unknown window is dropped, a rectangle is clamped, a focus goes to mapped windows only.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Moves (and, with a different size, resizes) a window.
    Place {
        /// The window.
        id: PolicyWindowId,
        /// Where its frame goes.
        rect: Rect,
        /// How it goes there; `None`: not specified (at once by default). Version 2.
        transition: Option<AnimationSpec>,
    },
    /// Focuses a window.
    Focus {
        /// The window.
        id: PolicyWindowId,
    },
    /// Puts a window in front. Its family comes along: its dialogs stay in front of it and
    /// its parent right behind them (a raised dialog is in front of its siblings).
    Raise {
        /// The window.
        id: PolicyWindowId,
    },
    /// Puts a window at the back with its dialogs; a dialog goes right in front of its
    /// parent, behind its siblings.
    Lower {
        /// The window.
        id: PolicyWindowId,
    },
    /// Shows or hides a window (its `hidden_by_policy`).
    SetVisible {
        /// The window.
        id: PolicyWindowId,
        /// Whether it is shown.
        visible: bool,
    },
    /// Sets a window's size mode. Normal on a fullscreen window takes it out of fullscreen
    /// to the mode it had before (a maximized window is maximized again; kokeWM's choice of
    /// 2026-11-16, no wire change).
    SetState {
        /// The window.
        id: PolicyWindowId,
        /// The size mode.
        state: WindowState,
        /// How it changes; `None`: not specified (at once by default). Version 2.
        transition: Option<AnimationSpec>,
    },
    /// Minimizes or restores a window.
    SetMinimized {
        /// The window.
        id: PolicyWindowId,
        /// Whether it is minimized.
        minimized: bool,
        /// How it goes; `None`: not specified (kokeWM's configuration). Version 2.
        transition: Option<AnimationSpec>,
    },
    /// Asks a window to close.
    Close {
        /// The window.
        id: PolicyWindowId,
    },
    /// Ends the user's move or resize of a window.
    CancelInteractive {
        /// The window.
        id: PolicyWindowId,
    },
    /// Starts a program.
    Spawn {
        /// The program and its arguments.
        argv: Vec<String>,
    },
    /// Replaces the policy's key bindings; kokeWM tells which it refused
    /// ([`Event::BindingsRefused`]).
    SetBindings(Vec<BindingDecl>),
    /// Tags a window ([`WindowInfo::tag`]); an empty tag takes it off.
    SetTag {
        /// The window.
        id: PolicyWindowId,
        /// At most [`MAX_TAG`](crate::check::MAX_TAG) bytes.
        tag: String,
    },
    /// kokeWM's own declarations instead of the policy's: its key bindings
    /// (FloatingPolicy's), no animation rules, its snap zone; the groups stay. A host sends
    /// it first in one batch with its declarations, on connecting and on every new
    /// generation. Version 2.
    ResetDeclarations,
    /// Replaces the policy's animation rules; the first that matches applies. A
    /// declaration. Version 2.
    SetAnimationRules(Vec<AnimationRule>),
    /// Replaces the policy's snap zones (none: no snapping). A declaration. Version 2.
    DeclareSnapZones(Vec<SnapZone>),
    /// Replaces the policy's groups; a window of a group no longer declared goes into the
    /// group its output shows. A declaration. Version 2.
    DeclareGroups(Vec<GroupDecl>),
    /// Puts a window into a group. Version 2.
    SetGroup {
        /// The window.
        id: PolicyWindowId,
        /// The group; `None`: none (it shows with every group of its output).
        group: Option<GroupId>,
    },
    /// An output shows a group. Version 2.
    ActivateGroup {
        /// The output.
        output: PolicyOutputId,
        /// The group.
        group: GroupId,
        /// How the switch goes; `None`: not specified (kokeWM's configuration).
        transition: Option<AnimationSpec>,
    },
    /// One slot of the UI, whole: a declaration, checked with the batch's other UI
    /// commands after the batch ([`crate::ui`]). Version 3.
    UiDeclare(Box<UiDeclare>),
    /// Changes to one slot's tree, or a window's diff from it, checked as `UiDeclare` is.
    /// Version 3.
    UiPatch(UiPatch),
    /// A cursor of the policy's, which kokeWM draws: a declaration, checked with the batch's
    /// other cursors after the batch ([`crate::cursor`]). Version 3.
    DeclareCursor(Box<DeclareCursor>),
    /// One effect of the policy's, which kokeWM evaluates: a declaration, its shape checked
    /// ([`crate::effect`]) and kept with the batch's other effects for the app. Version 4.
    DeclareEffect(Box<DeclareEffect>),
    /// One simulation of the policy's, which kokeWM runs while a window moves: a declaration,
    /// its shape checked ([`crate::simulation`]) and kept with the batch's other simulation
    /// changes for the app. Version 4.
    DeclareSimulation(Box<DeclareSimulation>),
    /// What each window does while it moves, the first rule that matches: a declaration, its
    /// shape checked ([`crate::simulation`]) and kept with the batch's other simulation
    /// changes for the app. Version 4.
    SetSimulationRules(Vec<SimulationRule>),
    /// One overview mode of the policy's, which kokeWM runs: a declaration, its shape checked
    /// ([`crate::overview`]) and kept with the batch's other overview changes for the app.
    /// Version 4.
    DeclareOverview(Box<DeclareOverview>),
    /// The answer to an [`OverviewCustom`]: closes the open mode, or chooses. Version 4.
    Overview(OverviewCommand),
    /// Move the pointer to a finite global logical point, clamped to the desktop. Version 6.
    WarpCursor(Point),
    /// The edges a window is tiled at from its next configure, until the policy says others
    /// (none in a maximize or fullscreen, a snap's while a move's drop snaps it). Version 6.
    SetTiled {
        /// The window.
        id: PolicyWindowId,
        /// Its edges.
        edges: TiledEdges,
    },
    /// Shows an overlay for a time, or lets it go now: no declaration, but checked, as one is,
    /// after the batch ([`crate::overlay`]). Version 8.
    ShowOverlay(Box<ShowOverlay>),
}

impl Command {
    /// The command's name, as the wire's (for the log).
    pub fn name(&self) -> &'static str {
        match self {
            Self::Place { .. } => "Place",
            Self::Focus { .. } => "Focus",
            Self::Raise { .. } => "Raise",
            Self::Lower { .. } => "Lower",
            Self::SetVisible { .. } => "SetVisible",
            Self::SetState { .. } => "SetState",
            Self::SetMinimized { .. } => "SetMinimized",
            Self::Close { .. } => "Close",
            Self::CancelInteractive { .. } => "CancelInteractive",
            Self::Spawn { .. } => "Spawn",
            Self::SetBindings(_) => "SetBindings",
            Self::SetTag { .. } => "SetTag",
            Self::ResetDeclarations => "ResetDeclarations",
            Self::SetAnimationRules(_) => "SetAnimationRules",
            Self::DeclareSnapZones(_) => "DeclareSnapZones",
            Self::DeclareGroups(_) => "DeclareGroups",
            Self::SetGroup { .. } => "SetGroup",
            Self::ActivateGroup { .. } => "ActivateGroup",
            Self::UiDeclare(_) => "UiDeclare",
            Self::UiPatch(_) => "UiPatch",
            Self::DeclareCursor(_) => "DeclareCursor",
            Self::DeclareEffect(_) => "DeclareEffect",
            Self::DeclareSimulation(_) => "DeclareSimulation",
            Self::SetSimulationRules(_) => "SetSimulationRules",
            Self::DeclareOverview(_) => "DeclareOverview",
            Self::Overview(_) => "OverviewCommand",
            Self::WarpCursor(_) => "WarpCursor",
            Self::SetTiled { .. } => "SetTiled",
            Self::ShowOverlay(_) => "ShowOverlay",
        }
    }

    /// The version of the contract that has this command (ADR-022 decision 2): a session
    /// of a lower version refuses it. A command whose transition is set needs version 2, and
    /// one whose transition, rules or snap zones' transitions have a part of version 4
    /// ([`AnimationSpec::version`], [`AnimationRule::version`]) needs version 4. The UI's,
    /// a cursor's and an overview mode's declarations need what their contents need
    /// ([`UiDeclare::version`], [`UiPatch::version`], [`DeclareCursor::version`],
    /// [`DeclareOverview::version`]).
    pub fn version(&self) -> u32 {
        match self {
            Self::Place { transition, .. }
            | Self::SetState { transition, .. }
            | Self::SetMinimized { transition, .. } => {
                transition.as_ref().map_or(1, AnimationSpec::version)
            }
            Self::ActivateGroup { transition, .. } => {
                transition.as_ref().map_or(2, AnimationSpec::version)
            }
            Self::SetAnimationRules(rules) => {
                rules.iter().map(AnimationRule::version).fold(2, u32::max)
            }
            Self::Focus { .. }
            | Self::Raise { .. }
            | Self::Lower { .. }
            | Self::SetVisible { .. }
            | Self::Close { .. }
            | Self::CancelInteractive { .. }
            | Self::Spawn { .. }
            | Self::SetBindings(_)
            | Self::SetTag { .. } => 1,
            Self::DeclareSnapZones(zones) => zones
                .iter()
                .filter_map(|zone| zone.transition.as_ref())
                .map(AnimationSpec::version)
                .fold(2, u32::max),
            Self::ResetDeclarations | Self::DeclareGroups(_) | Self::SetGroup { .. } => 2,
            Self::UiDeclare(declare) => declare.version(),
            Self::UiPatch(patch) => patch.version(),
            Self::DeclareCursor(declare) => declare.version(),
            Self::DeclareOverview(declare) => declare.version(),
            Self::DeclareEffect(_)
            | Self::DeclareSimulation(_)
            | Self::SetSimulationRules(_)
            | Self::Overview(_) => 4,
            Self::WarpCursor(_) | Self::SetTiled { .. } => 6,
            Self::ShowOverlay(_) => 8,
        }
    }
}

/// The policy host is ready: the first message of a session. Its shape is frozen in every
/// version of the contract (ADR-022 decision 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    /// The highest version of this contract the host speaks.
    pub protocol_version: u32,
    /// The host's name, for the log.
    pub host_name: String,
    /// The lowest version of this contract the host speaks; 0 (a host that does not send
    /// it): the same as `protocol_version`.
    pub min_version: u32,
}

/// The policy's answer to the [`Request`] with the same `seq`.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// The request's `seq`.
    pub seq: u64,
    /// The answer.
    pub reply: Reply,
    /// The commands the policy decided along with it: kokeWM applies them just before the
    /// answer, in the same batch, and drops them whenever it drops the answer. Version 2 (a
    /// version 1 host sends them as commands of its own just before the answer).
    pub along: Vec<Command>,
}

/// What kokeWM sends to a policy in another process.
#[derive(Clone, Debug, PartialEq)]
pub enum ToPolicy {
    /// kokeWM accepts the session; the whole world follows.
    Welcome {
        /// The version of this contract kokeWM chose: the highest both it and the host speak.
        protocol_version: u32,
        /// The caps of the UI kokeWM takes in this session: always from version 3, `None`
        /// below it.
        ui_limits: Option<UiLimits>,
        /// The caps of version 4's declarations kokeWM takes in this session: always from
        /// version 4, `None` below it.
        declaration_limits: Option<DeclarationLimits>,
    },
    /// A request to answer by its deadline.
    Request(Request),
    /// Asks for a `Pong` with the same nonce.
    Ping {
        /// Any value.
        nonce: u64,
    },
    /// The whole world: after `Welcome` on every (re)connection; in version 1 also before
    /// a request or an event whose world changed (but for its serial), and from version 2
    /// in answer to [`FromPolicy::Resync`]. The policy keeps the latest.
    FullState(World),
    /// What happened.
    Event(Event),
    /// From version 2, before a request or an event whose world changed: what changed.
    WorldDelta(WorldDelta),
}

/// What a policy in another process sends to kokeWM.
#[derive(Clone, Debug, PartialEq)]
pub enum FromPolicy {
    /// The host is ready.
    Hello(Hello),
    /// The answer to a request.
    Answer(Answer),
    /// The answer to a `Ping`.
    Pong {
        /// The ping's nonce.
        nonce: u64,
    },
    /// Commands the policy sends on its own (after an event).
    Commands(Vec<Command>),
    /// The host holds no world a [`WorldDelta`] applies to: kokeWM sends the whole world
    /// next. Version 2.
    Resync,
    /// An image the declarations name by its key. Version 3.
    DeclareImage(DeclareImage),
    /// A fragment shader the declarations name by its key. Version 4.
    DeclareShader(DeclareShader),
}

impl FromPolicy {
    /// The version of the contract that has this message: kokeWM drops it (and logs) in a
    /// session of a lower version. The commands inside are checked one by one
    /// ([`Command::version`]).
    pub fn version(&self) -> u32 {
        match self {
            Self::Hello(_) | Self::Answer(_) | Self::Pong { .. } | Self::Commands(_) => 1,
            Self::Resync => 2,
            Self::DeclareImage(_) => 3,
            Self::DeclareShader(_) => 4,
        }
    }
}

#[cfg(test)]
mod home_tests;
