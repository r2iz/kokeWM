// SPDX-License-Identifier: GPL-3.0-or-later
//! A declared overview mode as the policy gave it (m7-stage4-freeze 1.4), in kokeWM's own
//! vocabulary: the app maps the contract onto it (no wire type here) and
//! [`DeclaredMode::check`](super::check::DeclaredMode::check) checks it.

use koke_ui::animate::Precision;
use koke_ui::{Animation, Stage};

use super::super::Picked;
use crate::wm::groups::GroupId;

/// Where a mode's items come from.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Source {
    /// The policy's grid of groups; a change of the grid ends the mode.
    GroupGrid,
    /// The output's row of groups, counted from the one it showed at the open.
    GroupRow,
    /// The output's windows, minimized and hidden ones too.
    OutputWindows,
    /// The output's shown windows.
    ShownOutputWindows,
}

impl Source {
    /// The most items a `for_each` draws of it (the freeze's 64; more are not drawn).
    pub(crate) fn max_items(self) -> usize {
        super::check::MAX_ITEMS
    }
}

/// When a choice closes the mode.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Closing {
    AtOnce,
    /// After its closing motion; a refusal moves back from where it is.
    AfterMotion,
    /// After its closing motion and the policy's answer; a choice of what shows already asks
    /// nothing.
    AfterMotionAndAnswer,
}

/// The cause a mode asks the policy for a group with (the existing values only: J-5392).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum GroupCause {
    Expo,
    Cube,
}

/// The fixed properties of a mode that today's modes keep in `overview.rs`'s match (m7-plan
/// 4.6; J-5394). Whether an output change ends it is not one: [`super::facts::ends_on_output_change`]
/// derives it from the scene (CX2-9).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Properties {
    pub(crate) source: Source,
    pub(crate) closing: Closing,
    /// While the opening binding's modifiers (but Shift) stay held, the mode's keys are read
    /// without them; their release is its release input, if it declares one.
    pub(crate) holds_modifiers: bool,
    /// While it is open on an output, that output's group switch does not slide.
    pub(crate) shows_group_switch: bool,
    pub(crate) group_cause: GroupCause,
    pub(crate) window_source: Picked,
}

/// What a node shows.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum View {
    /// A group composited at the output's size (a miniature or a face).
    Group,
    /// One window's miniature.
    Window,
    /// The live windows where they are, each with an alpha (the fast switcher).
    WindowsInPlace,
}

/// A node of the scene, repeated once per item when `for_each`; its look is the frame
/// program's outputs from the places it names.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Template {
    pub(crate) view: View,
    pub(crate) for_each: bool,
    /// Nine outputs from here: the 3×3 homography of its unit square onto the output, row by
    /// row (the SDK's reading: J-6706).
    pub(crate) transform: usize,
    /// Two outputs from here: a brightness, then an alpha. None: 1 and 1.
    pub(crate) tint: Option<usize>,
    /// The output of its depth (eye-space z, larger is farther). None: 0.
    pub(crate) depth: Option<usize>,
    /// GROUP: the output's bottom and background panels under its windows.
    pub(crate) panels: bool,
}

/// The values a mode's programs read, every frame (the freeze's `OverviewSymbol`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Symbol {
    /// 0 closed .. 1 open.
    Open,
    /// The item's index (0 in the run of no item) and the count.
    Index,
    Count,
    /// The chosen item's index, and its motion's value.
    Choice,
    ChoiceMotion,
    DragX,
    DragY,
    Wheel,
    /// The output's physical size.
    OutputWidth,
    OutputHeight,
    /// The item's logical rectangle's edges (the output's in the run of no item).
    ItemLeft,
    ItemTop,
    ItemRight,
    ItemBottom,
    /// The grid's rows and columns.
    Rows,
    Columns,
}

/// Where one input of a program comes from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Input {
    Symbol(Symbol),
    /// A driven value: the mode's by place, then the item's (frame programs only).
    Value(usize),
    /// A config.toml number by its path, resolved when the mode opens.
    Config(String),
}

/// A program as declared: KIR1's bytes and where each input comes from, in order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProgramParts {
    pub(crate) code: Vec<u8>,
    pub(crate) inputs: Vec<Input>,
}

/// A value an open mode drives: its target program (one output), how it moves, how it
/// lands.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ValueParts {
    pub(crate) target: ProgramParts,
    pub(crate) animation: Animation,
    pub(crate) precision: Precision,
}

/// A constant, or a config.toml path over it (the freeze's `*_from_config`; J-5555): the
/// configured value where the configuration has the path, else the constant.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Configured<T> {
    pub(crate) value: T,
    pub(crate) from_config: Option<String>,
}

impl<T> Configured<T> {
    /// Just `value`.
    #[cfg(test)]
    pub(crate) fn constant(value: T) -> Self {
        Self {
            value,
            from_config: None,
        }
    }
}

/// Where the drag's first axis snaps on release.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum SnapTo {
    /// It stays where it was let go.
    Nowhere,
    /// To multiples of this.
    Multiple(f64),
    /// To pages of `period / COUNT` (J-5556).
    Pages(Paging),
}

/// Paging: a page is `period / COUNT` wide (COUNT: the items when the mode opened).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Paging {
    /// Finite and above 0 (the cube: 2π).
    pub(crate) period: f64,
    pub(crate) reversed: bool,
}

/// A value the pointer drags while a button is held, and where it snaps.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Drag {
    /// Per logical px of the pointer, the first axis's and the second's.
    pub(crate) scale_x: Configured<f64>,
    pub(crate) scale_y: Configured<f64>,
    /// The second axis's ends: koke-ui's `Clamp` (the freeze's `min_y`, `max_y`: the cube's
    /// tilt) or `Rubber` (ADR-032 decision 15; the freeze carries no field for it yet).
    pub(crate) edge_y: Option<Stage>,
    pub(crate) snap: SnapTo,
    /// The snap's motion: timed (from where it is let go) or a spring (from the release's
    /// velocity; m7-plan 12.10).
    pub(crate) snap_animation: Configured<Animation>,
    /// What the release does after the snap (none: nothing).
    pub(crate) on_release: Option<Action>,
}

/// The wheel's step of a value (m7-plan 12.11; J-6107).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Wheel {
    /// Per notch.
    pub(crate) step: Configured<f64>,
    pub(crate) min: f64,
    pub(crate) max: f64,
}

/// A way to move the choice: an edge's, or a corner's (a diagonal step: the user's answer U6,
/// J-6694).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Direction {
    Left,
    Right,
    Up,
    Down,
    UpLeft,
    UpRight,
    DownLeft,
    DownRight,
}

impl Direction {
    /// Its step on the items' places: columns to the right, rows down.
    pub(crate) fn delta(self) -> (i64, i64) {
        match self {
            Self::Left => (-1, 0),
            Self::Right => (1, 0),
            Self::Up => (0, -1),
            Self::Down => (0, 1),
            Self::UpLeft => (-1, -1),
            Self::UpRight => (1, -1),
            Self::DownLeft => (-1, 1),
            Self::DownRight => (1, 1),
        }
    }
}

/// What an input does (ADR-032 decision 15's fixed set and Custom).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Show the chosen group (the mode's group cause).
    ShowGroup,
    /// Show the chosen window (the mode's window source).
    ShowWindow,
    /// Move the choice by a step (−1, +1).
    Step(i32),
    /// Move the choice to a number (1..).
    Number(u32),
    Direction(Direction),
    /// Close without choosing.
    Close,
    /// Ask the policy; the scene stays as it is meanwhile.
    Custom(u32),
    /// A click on a GROUP view: the topmost shown window of that group under the point, else
    /// the group ([`super::rules::under_pointer`]).
    ShowUnderPointer,
    /// Send a window into a group of the mode's output's grid (version 5; m8-plan 3.3).
    Send(Send),
}

/// A send of a window into a group of the mode's output's grid (m8-stage5-freeze 1.2).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Send {
    pub(crate) window: SendWindow,
    pub(crate) to: SendTo,
    /// After it, show that group as [`Action::ShowGroup`] does, and close.
    pub(crate) follow: bool,
}

/// The window a send sends.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SendWindow {
    /// The window a drop's press lifted.
    Dragged,
    /// The topmost shown window under the pointer in a GROUP view.
    UnderPointer,
    /// The chosen item, a window.
    Chosen,
}

/// The group a send sends into.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SendTo {
    /// The GROUP view's item under the pointer.
    UnderPointer,
    /// The chosen item, a group.
    Chosen,
    /// The grid's cell of this number, row by row (holes counted).
    Number(u32),
    /// The cell next to the window's own group's that way, on past holes.
    Direction(Direction),
}

/// What triggers an input while the mode is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum On {
    /// A key in a binding's form ("Return", "Shift+Tab").
    Key(String),
    /// A click on the template of this place.
    Click(usize),
    /// The release of the opening binding's held modifiers (but Shift).
    Release,
    /// A window lifted from the template of this place and let go (version 5): the template's
    /// click acts at the release that did not lift (m8-plan 3.3).
    Drop(usize),
}

/// An input the mode takes, and what it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModeInput {
    pub(crate) on: On,
    pub(crate) action: Action,
}

/// A declared mode, whole, as the app hands it over.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ModeParts {
    pub(crate) properties: Properties,
    /// RGBA8 behind the nodes.
    pub(crate) background: Configured<u32>,
    pub(crate) templates: Vec<Template>,
    /// Reads the symbols, the driven values and config numbers; its outputs are the
    /// templates'.
    pub(crate) frame: ProgramParts,
    pub(crate) inputs: Vec<ModeInput>,
    pub(crate) drag: Option<Drag>,
    pub(crate) wheel: Option<Wheel>,
    /// Its opening and closing (the frame program reads [`Symbol::Open`]).
    pub(crate) open_animation: Configured<Animation>,
    /// At most 8: the mode's own driven values.
    pub(crate) mode_values: Vec<ValueParts>,
    /// At most 4: each item's driven values, kept by the item's stable ID.
    pub(crate) item_values: Vec<ValueParts>,
    /// Hovering a `for_each` node chooses its item (today's expo).
    pub(crate) pointer_chooses: bool,
}

/// An item's stable ID: its state carries over by it from frame to frame.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum ItemId {
    Window(koke_policy::contract::PolicyWindowId),
    Group(GroupId),
}
