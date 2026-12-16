// SPDX-License-Identifier: GPL-3.0-or-later
//! Overview modes the policy declares and kokeWM runs (version 4; ADR-032 decision 15, m7-plan
//! 4.6, m7-stage4-freeze 1.4): the policy (C#) declares each mode once, with where its items
//! come from, how a choice closes it, its scene's node templates and the frame program (KIR1,
//! bytes here) that places them, its driven values, and what its keys, clicks, drag and wheel
//! do; kokeWM opens it, evaluates its programs every frame and acts on its inputs by fixed
//! rules. A Custom action asks the policy ([`OverviewCustom`]), which answers with an
//! [`OverviewCommand`].

use super::effect::{EffectPrecision, IrProgram};
use super::groups::{GroupId, GroupSwitchCause};
use super::snap::SnapEdge;
use super::ui::UiAnimation;
use super::{ActivationSource, BindingFlags, PolicyOutputId, PolicyWindowId};

/// Identifies an overview mode the policy declared; the policy numbers them.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OverviewModeId(pub u32);

/// Where a mode's items come from.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverviewSource {
    /// The policy's grid of groups; a change of the grid ends the mode.
    GroupGrid,
    /// The output's row of groups, from the one shown when it opened.
    GroupRow,
    /// The output's windows, minimized and hidden ones too.
    OutputWindows,
    /// The output's shown windows.
    ShownOutputWindows,
}

/// When a choice closes the mode.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverviewClosing {
    /// At once.
    AtOnce,
    /// After its closing motion; a refusal moves back from where it is.
    AfterMotion,
    /// After its closing motion and the policy's answer; a choice of what already shows asks
    /// nothing.
    AfterMotionAndAnswer,
}

/// What a node shows.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverviewView {
    /// A group composited at the output's size (a miniature or a face).
    Group,
    /// One window's miniature.
    Window,
    /// The live windows where they are, with an alpha each.
    WindowsInPlace,
}

/// A node template of the scene, repeated once per item of the source when `for_each`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct OverviewNode {
    /// What it shows.
    pub view: OverviewView,
    /// Once per item of the source.
    pub for_each: bool,
    /// The first of the 9 frame outputs that hold its 3x3 homography to the output, row by
    /// row.
    pub transform: u32,
    /// The first of the 2 frame outputs that hold its brightness and alpha; `None`: 1 and 1.
    pub tint: Option<u32>,
    /// A GROUP view draws the output's bottom and background panels under its windows.
    pub panels: bool,
    /// The frame output that holds its eye-space depth (larger is farther); `None`: 0.
    pub depth: Option<u32>,
}

/// A value an open mode drives: kokeWM keeps its value and velocity and retargets it.
#[derive(Clone, Debug, PartialEq)]
pub struct OverviewValue {
    /// Its target (overview symbols and config values; one output); `None` is refused.
    pub target: Option<IrProgram>,
    /// How it moves to its target; `None` is refused.
    pub animation: Option<UiAnimation>,
    /// How it lands.
    pub precision: EffectPrecision,
}

/// What an input of an open mode does.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverviewAction {
    /// Shows the chosen group.
    ShowGroup,
    /// Shows the chosen window.
    ShowWindow,
    /// Moves the choice by a step (-1, +1).
    Step(i32),
    /// Moves the choice to a number (1..).
    Number(u32),
    /// Moves the choice in a direction.
    Direction(SnapEdge),
    /// Closes without choosing.
    Close,
    /// Asks the policy ([`OverviewCustom`]) with this action number.
    Custom(u32),
    /// Shows the window under the pointer in a GROUP view, else the item's group.
    ShowUnderPointer,
    /// Sends a window into a group of the mode's output's grid. Version 5.
    SendWindow(OverviewSend),
}

/// A window sent into a group of the mode's output's grid of groups (version 5;
/// m8-stage5-freeze 1.2): kokeWM applies it by its rules and tells it as
/// [`Event::WindowChanged`](super::Event::WindowChanged) with the mode (m8-plan 3.3).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct OverviewSend {
    /// Which window; `None` is refused.
    pub window: Option<OverviewSendWindow>,
    /// Into which group; `None` is refused.
    pub to: Option<OverviewSendTarget>,
    /// After it, show that group as [`OverviewAction::ShowGroup`] does, and close; `false`: the
    /// mode stays open.
    pub follow: bool,
}

/// The window an [`OverviewSend`] sends.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverviewSendWindow {
    /// The window a [`OverviewTrigger::Drop`] lifted (a drop's action alone).
    Dragged,
    /// The topmost shown window under the pointer in a GROUP view (a group source's mode
    /// alone).
    UnderPointer,
    /// The chosen item, a window (a window source's mode alone).
    Chosen,
}

/// The group an [`OverviewSend`] sends into.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverviewSendTarget {
    /// The GROUP view's item under the pointer (a group source's mode alone).
    UnderPointer,
    /// The chosen item, a group (a group source's mode alone).
    Chosen,
    /// The output's grid's cell of this number, row by row (1 to 64; holes count).
    Number(u32),
    /// The cell next to the window's own group that way.
    Direction(SnapEdge),
}

/// What an input of an open mode is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverviewTrigger {
    /// A key, in a binding's form.
    Key(String),
    /// A click on a node: the node's place.
    Click(u32),
    /// The release of the opening binding's held modifiers (but Shift).
    Release,
    /// A window lifted from a node and released over another: the node's place (a `for_each`
    /// GROUP template of a [`OverviewSource::GroupGrid`] mode). Version 5.
    Drop(u32),
}

/// A key, a click or a release the mode takes while it is open.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OverviewInput {
    /// The input.
    pub on: OverviewTrigger,
    /// What it does; `None` is refused.
    pub action: Option<OverviewAction>,
}

/// Paging: the first axis snaps to `period / COUNT` wide pages and chooses the page's item.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct OverviewPaging {
    /// The axis's period (the cube: 2π); finite and above 0.
    pub period: f64,
    /// Page k chooses item -k instead of k.
    pub reversed: bool,
}

/// How a drag's first axis snaps on release.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum OverviewSnap {
    /// To multiples of this.
    Multiple(f32),
    /// To pages of the item count.
    Pages(OverviewPaging),
}

/// A value the pointer drags while a button is held, and where it snaps.
#[derive(Clone, Debug, PartialEq)]
pub struct OverviewDrag {
    /// The first axis's value per logical px of the pointer.
    pub scale_x: f32,
    /// The second's; `None`: as the first's.
    pub scale_y: Option<f32>,
    /// A config number over `scale_x`; `None` (the wire's empty string): none.
    pub scale_x_from_config: Option<String>,
    /// A config number over the second axis's scale; `None`: none.
    pub scale_y_from_config: Option<String>,
    /// The second axis's lower clamp, radians; `None`: none.
    pub min_y: Option<f32>,
    /// Its upper clamp; `None`: none.
    pub max_y: Option<f32>,
    /// How the first axis snaps; `None`: it does not.
    pub snap_to: Option<OverviewSnap>,
    /// The snap's motion (a snap needs it).
    pub snap_animation: Option<UiAnimation>,
    /// A config animation over the snap's motion; `None`: none.
    pub snap_animation_from_config: Option<String>,
    /// What the release does after the snap; `None`: nothing.
    pub on_release: Option<OverviewAction>,
}

/// A wheel notch steps a value by `step`, within `min..=max`.
#[derive(Clone, Debug, PartialEq)]
pub struct OverviewWheel {
    /// Per notch.
    pub step: f32,
    /// A config number over `step`; `None`: none.
    pub step_from_config: Option<String>,
    /// The least value.
    pub min: f32,
    /// The most value.
    pub max: f32,
}

/// The pointer's way to open a mode: modifiers and a button held, then a drag.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OverviewPointerEntry {
    /// Modifiers in a binding's form ("Alt+Ctrl"), held exactly.
    pub modifiers: String,
    /// BTN_LEFT, BTN_RIGHT or BTN_MIDDLE.
    pub button: u32,
}

/// What opens a mode.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverviewOpener {
    /// Keys in a binding's form ("Super+E").
    Key(String),
    /// Modifiers and a button.
    Pointer(OverviewPointerEntry),
}

/// How a mode opens.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OverviewEntry {
    /// The keys or the pointer.
    pub kind: OverviewOpener,
    /// A binding's flags.
    pub flags: BindingFlags,
    /// config.toml's `[bindings]` action that names the mode; `None`: none.
    pub config_action: Option<String>,
}

/// One overview mode's declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct OverviewBody {
    /// How it opens; `None` is refused.
    pub entry: Option<OverviewEntry>,
    /// Where its items come from.
    pub source: OverviewSource,
    /// When a choice closes it.
    pub closing: OverviewClosing,
    /// While the opening binding's modifiers (but Shift) stay held, the mode's keys are read
    /// without them; their release is its release input, if it declares one.
    pub holds_modifiers: bool,
    /// While it is open on an output, that output's group switch does not slide.
    pub shows_group_switch: bool,
    /// The cause it asks a group switch with.
    pub group_cause: GroupSwitchCause,
    /// The source it asks an activation with.
    pub window_source: ActivationSource,
    /// RGBA8 behind the nodes.
    pub background: u32,
    /// The node templates, in drawing order for equal depths.
    pub nodes: Vec<OverviewNode>,
    /// The frame program; `None` is refused.
    pub frame: Option<IrProgram>,
    /// Its keys, clicks and release.
    pub inputs: Vec<OverviewInput>,
    /// Its drag; `None`: none.
    pub drag: Option<OverviewDrag>,
    /// Its wheel; `None`: none.
    pub wheel: Option<OverviewWheel>,
    /// Its opening and closing motion; `None` is refused.
    pub open_animation: Option<UiAnimation>,
    /// The mode's own driven values.
    pub mode_values: Vec<OverviewValue>,
    /// Each item's driven values.
    pub item_values: Vec<OverviewValue>,
    /// A config colour over `background`; `None`: none.
    pub background_from_config: Option<String>,
    /// A config animation over `open_animation`; `None`: none.
    pub open_animation_from_config: Option<String>,
    /// Hovering a `for_each` node chooses its item.
    pub pointer_chooses: bool,
}

/// The values a mode's frame program reads.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverviewSymbol {
    /// 0 closed .. 1 open.
    Open,
    /// The item's index (for_each).
    Index,
    /// The item count.
    Count,
    /// The chosen item's index.
    Choice,
    /// The choice's motion's value (a scroll).
    ChoiceMotion,
    /// The drag's first axis.
    DragX,
    /// The drag's second axis.
    DragY,
    /// The wheel's value.
    Wheel,
    /// The output's physical width.
    OutputWidth,
    /// The output's physical height.
    OutputHeight,
    /// The item's logical rectangle's left edge.
    ItemLeft,
    /// Its top edge.
    ItemTop,
    /// Its right edge.
    ItemRight,
    /// Its bottom edge.
    ItemBottom,
    /// The grid's rows.
    Rows,
    /// The grid's columns.
    Columns,
}

impl OverviewSymbol {
    /// Every symbol, in the contract's order (its wire value is its place + 1).
    pub const ALL: [OverviewSymbol; 16] = [
        Self::Open,
        Self::Index,
        Self::Count,
        Self::Choice,
        Self::ChoiceMotion,
        Self::DragX,
        Self::DragY,
        Self::Wheel,
        Self::OutputWidth,
        Self::OutputHeight,
        Self::ItemLeft,
        Self::ItemTop,
        Self::ItemRight,
        Self::ItemBottom,
        Self::Rows,
        Self::Columns,
    ];
}

impl OverviewInput {
    /// Whether it is of version 5: a drop, or a send.
    fn is_of_version_5(&self) -> bool {
        matches!(self.on, OverviewTrigger::Drop(_))
            || matches!(self.action, Some(OverviewAction::SendWindow(_)))
    }
}

/// One overview mode, whole: another of the same id replaces it.
#[derive(Clone, Debug, PartialEq)]
pub struct DeclareOverview {
    /// Its id.
    pub id: OverviewModeId,
    /// `None`: the id is forgotten (an open mode of it closes first).
    pub body: Option<OverviewBody>,
    /// The default package's.
    pub default_package: bool,
    /// The host's revision of the declaration (not 0 with a body); [`OverviewCustom`] carries
    /// it back.
    pub revision: u32,
}

impl DeclareOverview {
    /// The version of the contract it needs: 5 with a drop or a send (an input's, or the
    /// drag's release's), else 4.
    pub fn version(&self) -> u32 {
        let Some(body) = &self.body else {
            return 4;
        };
        let sends_on_release = body
            .drag
            .as_ref()
            .is_some_and(|drag| matches!(drag.on_release, Some(OverviewAction::SendWindow(_))));
        if sends_on_release || body.inputs.iter().any(OverviewInput::is_of_version_5) {
            5
        } else {
            4
        }
    }
}

/// What an [`OverviewCommand`] does.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverviewCommandKind {
    /// Closes the mode.
    Close,
    /// Chooses what the Custom action was on.
    Choose,
}

/// The policy's answer to one [`OverviewCustom`]: kokeWM applies it once, when the connection,
/// instance and request match one it has not answered yet.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct OverviewCommand {
    /// The mode.
    pub mode: OverviewModeId,
    /// What it does.
    pub kind: OverviewCommandKind,
    /// The custom action's instance.
    pub instance: u32,
    /// The custom action's request.
    pub request: u32,
}

/// A Custom action of an open mode (kokeWM to the policy).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct OverviewCustom {
    /// The mode.
    pub mode: OverviewModeId,
    /// The action's number.
    pub action: u32,
    /// The chosen window, if a window is chosen.
    pub window: Option<PolicyWindowId>,
    /// The chosen group, if a group is chosen.
    pub group: Option<GroupId>,
    /// The output the mode is open on.
    pub output: PolicyOutputId,
    /// The mode's declaration's revision.
    pub revision: u32,
    /// kokeWM's, new each time a mode opens (not 0).
    pub instance: u32,
    /// kokeWM's, new for each Custom action within an instance (not 0).
    pub request: u32,
}
