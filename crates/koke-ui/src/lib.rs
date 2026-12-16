// SPDX-License-Identifier: GPL-3.0-or-later
//! The UI tree of kokeWM's decorations (ADR-031 decision 2; m6-plan 3.25, 4.1): it holds a
//! declared tree, applies diffs to it, resolves its styles in a window's state, lays it out,
//! hits it and turns it into what to draw, in logical px.
//!
//! It knows no contract type, Wayland, GPU or text shaping: the app maps the contract's
//! declarations onto [`Decoration`] and [`Op`], measures text through [`TextMeasure`], and
//! drives the springs and tracks through [`Animator`], with the pure models of
//! [`animate`]. taffy lays out inside and shows in no public type.
//!
//! One window's decoration, each step a pure function of the one before:
//!
//! 1. [`Tree`] (a checked [`Decoration`]; an [`Instance`] is a slot's tree and a window's
//!    diff),
//! 2. [`Selection`] (the [`Combination`] of the window's [`WindowFacts`] and the pointer's
//!    [`PointerState`]: presence and [`Resolved`] styles),
//! 3. [`LayoutInput`] (texts measured; owned, so that a tree of more than
//!    [`limits::SYNC_LAYOUT_NODES`] nodes, or of a cost over [`limits::SYNC_LAYOUT_COST`],
//!    goes to the [`LayoutWorker`]) and [`Layout`],
//! 4. [`HitTable`] and [`UiScene`].
//!
//! [`build`] makes steps 2 to 4 in one pure call, with every present node's [`Look`] at rest
//! ([`Built`]), so that the [`LayoutWorker`] builds a window's decoration at rest as the main
//! loop would ([`LayoutJob`]); [`presence`] counts a tree's present nodes and where its
//! layout runs from its `present` markers alone, before it is selected.

pub mod animate;
pub mod limits;

mod build;
mod golden;
mod hit;
mod layout;
mod motion;
mod node;
mod patch;
mod presence;
mod resolve;
mod resolved;
mod rounded;
mod scene;
mod state;
mod style;
mod tree;
mod walked;
mod worker;

pub use build::{Built, build, build_from};
pub use golden::describe;
pub use hit::{Action, Hit, HitTable};
pub use layout::{
    FixedAdvance, Flip, Laid, Layout, LayoutInput, Moved, Place, TextMeasure, TextRun, TextSize,
    UiPoint, UiRect, UiSpace, WindowSize, layout,
};
pub use motion::{
    Animation, BindTarget, Binding, BindingSource, InputComponent, Motion, MotionValue, Property,
    PropertyAnimation, Segment, SpinBack, SpringSpec, Stage, Track, Trigger,
};
pub use node::{Content, Edges, Icon, Node, NodeId, Role, Text};
pub use patch::{Instance, Op, StyleState, Target};
pub use presence::{Presence, presence};
pub use resolve::{PointerState, Selected, Selection};
pub use resolved::Resolved;
pub use rounded::client_contains;
pub use scene::{Animator, AtRest, Item, Look, Paint, Part, TextPaint, UiScene};
pub use state::{
    Atom, Case, Combination, Mask, MatchField, MatchKind, Matcher, StateAtom, StateSet, StateSpace,
    WindowFacts,
};
pub use style::{
    Align, Anchor, Backdrop, Blend, Color, Direction, Fill, Fit, FontFamily, GenericFamily,
    Gradient, GradientShape, ImageFill, Justify, Length, Origin, Overflow, Radial, ShaderFill,
    Shadow, Sides, Stop, Style, TextAlign, TextShadow, Vec2,
};
pub use tree::{Decoration, Insets, InsetsCase, Tree, TreeError, Visit};
pub use worker::{LayoutDone, LayoutJob, LayoutWorker, LayoutWorkerError, Leftovers};
