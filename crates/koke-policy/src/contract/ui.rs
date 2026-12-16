// SPDX-License-Identifier: GPL-3.0-or-later
//! The UI the policy declares and kokeWM draws (version 3; ADR-031; m6-plan 4.3, 4.3a;
//! m6-stage3-freeze 1.4, 1.5): the decorations of the server-side-decorated windows, as trees
//! of [`UiNode`]s in slots ([`UiDeclare`]) and changes to them ([`UiPatch`]).
//!
//! A field that the wire may leave out is an `Option` whose `None` is the meaning the wire
//! gives its absence (m6-plan 4.3a, the table of defaults); [`crate::ui`] checks a tree
//! against the caps and the rules of the UI.

mod motion;
mod state;
mod style;

pub use motion::{
    UiAnimation, UiBindTarget, UiBinding, UiClamp, UiInputComponent, UiInteraction, UiMap,
    UiMotion, UiMotionValue, UiProperty, UiPropertyAnimation, UiRubber, UiSegment, UiSpring,
    UiStage, UiTrack, UiTrigger,
};
pub use state::{
    UiAtom, UiCase, UiInsetsCase, UiMask, UiMatchField, UiMatchKind, UiMatcher, UiRebuildInputs,
    UiStateAtom, UiStateNotice, UiStateSpace,
};
pub use style::{
    UiAlign, UiAnchor, UiBackdrop, UiBlend, UiDirection, UiEdges, UiFill, UiFit, UiFontFamily,
    UiGenericFamily, UiGradient, UiGradientShape, UiImageFill, UiJustify, UiLength, UiOrigin,
    UiOverflow, UiRadial, UiShaderFill, UiShadow, UiStop, UiStyle, UiTextAlign, UiTextShadow,
    UiVec2,
};

use super::{PolicyWindowId, ResizeEdges, WindowMatch};

/// A node's id: the SDK's structural id, the same across hot reloads; unique in its slot,
/// not 0. kokeWM reads nothing in it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UiNodeId(pub u32);

/// The caps of the UI kokeWM announces at the handshake (`Welcome`, from version 3): a later
/// kokeWM may raise them without breaking a host, and never lowers them below version 3's
/// ([`crate::ui::limits::announced`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct UiLimits {
    /// The most nodes of one slot's tree, and of a window's after its diff.
    pub max_nodes: u32,
}

/// A slot's id, given by the host. Declaring an id again replaces its slot, in its place.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UiSlotId(pub u32);

/// The whole of one slot instead of what it had ([`Command::UiDeclare`](super::Command)).
#[derive(Clone, Debug, PartialEq)]
pub struct UiDeclare {
    /// The slot.
    pub slot: UiSlotId,
    /// What the slot holds; `None`: the slot is forgotten, and its windows take the next
    /// decoration that matches.
    pub kind: Option<UiSlotKind>,
    /// The host's revision of this declaration, not 0; another for each declaration of the
    /// slot. Patches, notices and events name it.
    pub revision: u32,
}

impl UiDeclare {
    /// The version of the contract its contents need: the highest a node of its tree needs
    /// ([`UiNode::needs`]) or an atom of its space or rebuild inputs needs, at least 3.
    pub fn version(&self) -> u32 {
        match &self.kind {
            Some(UiSlotKind::Decoration(decoration)) => {
                decoration.root.needs().max(decoration.atoms_need())
            }
            None => 3,
        }
    }
}

impl UiDecoration {
    /// The highest version an atom of its space or rebuild inputs needs, at least 3.
    pub(crate) fn atoms_need(&self) -> u32 {
        let space = self.space.iter().flat_map(|s| &s.atoms);
        let rebuilt = self.rebuild_on.iter().flat_map(|r| &r.atoms);
        space
            .chain(rebuilt)
            .map(|atom| match atom {
                UiAtom::State(state) => state.needs(),
                UiAtom::Matcher(_) => 3,
            })
            .fold(3, u32::max)
    }
}

impl UiPatch {
    /// The version of the contract its changes need: the highest a node or a style it brings
    /// needs ([`UiNode::needs`]), at least 3.
    pub fn version(&self) -> u32 {
        self.ops
            .iter()
            .map(|op| match op {
                UiOp::Replace(node) | UiOp::UpdateNode(node) => node.needs(),
                UiOp::Insert(insert) => insert.node.needs(),
                UiOp::SetStyle(set) => set.style.as_ref().map_or(3, UiStyle::needs),
                UiOp::Remove(_) | UiOp::SetText(_) | UiOp::SetInsets(_) | UiOp::SetMotion(_) => 3,
            })
            .fold(3, u32::max)
    }
}

impl UiNode {
    /// The version of the contract it and the nodes under it need: 5 with a part of version 5
    /// (window app icon, text shadows, the animation of [`UiProperty::TextShadows`], or a
    /// binding of version 5: [`UiBinding::needs`]), else 4 with a shader fill, else 3.
    pub(crate) fn needs(&self) -> u32 {
        if self.content == UiContent::WindowAppIcon {
            return 5;
        }
        let styles = [&self.style, &self.hover, &self.pressed]
            .into_iter()
            .flatten()
            .chain(self.cases.iter().map(|c| &c.style))
            .map(UiStyle::needs);
        let animations = self.animations.iter().map(|a| match a.property {
            UiProperty::TextShadows => 5,
            _ => 3,
        });
        let bindings = self.bindings.iter().map(UiBinding::needs);
        let children = self.children.iter().map(UiNode::needs);
        styles
            .chain(animations)
            .chain(bindings)
            .chain(children)
            .fold(3, u32::max)
    }
}

impl UiBinding {
    /// The version of the contract it needs: 5 when it drives [`UiBindTarget::TextShadowMix`],
    /// reads [`UiInputComponent::Angle`], or has a chase, a spin back or milliseconds per degree
    /// (present: not 0, NaN too), else 3.
    pub(crate) fn needs(&self) -> u32 {
        let turns =
            self.chase.is_some() || self.spin_back.is_some() || self.spin_back_ms_per_degree != 0.0;
        if self.target == UiBindTarget::TextShadowMix
            || self.component == UiInputComponent::Angle
            || turns
        {
            5
        } else {
            3
        }
    }
}

impl UiStyle {
    /// The version of the contract it needs: 5 with text shadows, 4 with a fill by a shader,
    /// else 3.
    fn needs(&self) -> u32 {
        if self.text_shadows.is_some() {
            5
        } else if matches!(self.fill, Some(UiFill::Shader(_))) {
            4
        } else {
            3
        }
    }
}

/// What a slot holds.
#[derive(Clone, Debug, PartialEq)]
pub enum UiSlotKind {
    /// A decoration.
    Decoration(UiDecoration),
}

/// The decoration of the server-side-decorated windows that match.
#[derive(Clone, Debug, PartialEq)]
pub struct UiDecoration {
    /// Which windows; `None`: every window.
    pub window_match: Option<WindowMatch>,
    /// The insets around the window; `None`: 0 on every side.
    pub insets: Option<UiInsets>,
    /// The tree, with exactly one [`UiContent::ClientArea`].
    pub root: UiNode,
    /// The state space; `None`: no atom, one combination.
    pub space: Option<UiStateSpace>,
    /// The insets by window state, the first that holds (at most 16).
    pub insets_cases: Vec<UiInsetsCase>,
    /// The default package's slot (m6-plan 3.63).
    pub default_package: bool,
    /// What asks for a rebuild; `None`: nothing.
    pub rebuild_on: Option<UiRebuildInputs>,
}

/// Whole logical pixels around the window, 0 to 256 each.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct UiInsets {
    /// Above the window.
    pub top: u32,
    /// Right of it.
    pub right: u32,
    /// Below it.
    pub bottom: u32,
    /// Left of it.
    pub left: u32,
}

/// One node of a tree.
#[derive(Clone, Debug, PartialEq)]
pub struct UiNode {
    /// Its id.
    pub id: UiNodeId,
    /// What kokeWM does with it; `None`: no role (its press and drag go to the nearest role
    /// on the way to the root).
    pub role: Option<UiRole>,
    /// The edges of a [`UiRole::ResizeEdge`]; `None` or all false: every edge.
    pub edges: Option<ResizeEdges>,
    /// Its children (a box's only).
    pub children: Vec<UiNode>,
    /// What it shows.
    pub content: UiContent,
    /// The base style; `None`: every field unspecified.
    pub style: Option<UiStyle>,
    /// Over the cases while the pointer is on it; `None`: none.
    pub hover: Option<UiStyle>,
    /// Over hover while a button is held on it; `None`: none.
    pub pressed: Option<UiStyle>,
    /// The band of a [`UiRole::ResizeEdge`], logical pixels (0 to 32); `None`: 4.
    pub edge_band: Option<u32>,
    /// Its draw-only tracks; `None`: none.
    pub motion: Option<UiMotion>,
    /// Overrides by state, the first that holds (at most 16).
    pub cases: Vec<UiCase>,
    /// The combinations it is in; `None`: every one.
    pub present: Option<UiMask>,
    /// Its and its subtree's default animation; `None`: its parent's.
    pub animation: Option<UiAnimation>,
    /// Animations by property, one per property.
    pub animations: Vec<UiPropertyAnimation>,
    /// Interaction-driven values (at most 4).
    pub bindings: Vec<UiBinding>,
}

impl UiNode {
    /// A box with this id and nothing else.
    pub fn new(id: UiNodeId) -> Self {
        Self {
            id,
            role: None,
            edges: None,
            children: Vec::new(),
            content: UiContent::Box,
            style: None,
            hover: None,
            pressed: None,
            edge_band: None,
            motion: None,
            cases: Vec::new(),
            present: None,
            animation: None,
            animations: Vec::new(),
            bindings: Vec::new(),
        }
    }
}

/// What kokeWM does with a node on its own; only [`UiRole::Custom`] nodes' clicks go to the
/// policy.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiRole {
    /// Closes the window.
    Close,
    /// Maximizes it, or restores a maximized window.
    Maximize,
    /// Minimizes it.
    Minimize,
    /// A drag moves it.
    Move,
    /// A drag resizes it at the node's edges.
    ResizeEdge,
    /// The title's text; a drag moves the window.
    Title,
    /// A click goes to the policy ([`Event::Ui`](super::Event::Ui)).
    Custom,
}

/// What a node shows.
#[derive(Clone, Debug, PartialEq)]
pub enum UiContent {
    /// Nothing but its style: a box (the one content with children).
    Box,
    /// A text.
    Text(UiText),
    /// A [`DeclareImage`](super::DeclareImage)'s image, by its key.
    ImageKey(Vec<u8>),
    /// Where the window goes (exactly one per decoration tree).
    ClientArea,
    /// A built-in glyph.
    Icon(UiIcon),
    /// A decoration leaf for the window's resolved app icon, sized by the node's style.
    /// kokeWM draws it at the output scale. Version 5.
    WindowAppIcon,
}

/// A built-in glyph; a window-state switch (maximize, restore) is two nodes with `present`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiIcon {
    /// Close.
    Close,
    /// Maximize.
    Maximize,
    /// Restore.
    Restore,
    /// Minimize.
    Minimize,
}

/// A text node's text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiText {
    /// This text, at most 4 KiB (the wire's absent kind is the empty one).
    Literal(String),
    /// The window's title, cut to 512 bytes.
    WindowTitle,
    /// The window's app id.
    WindowAppId,
}

/// Changes to one slot's tree ([`Command::UiPatch`](super::Command)): applied in order, all
/// or none.
#[derive(Clone, Debug, PartialEq)]
pub struct UiPatch {
    /// The slot.
    pub slot: UiSlotId,
    /// The changes, at most 1024.
    pub ops: Vec<UiOp>,
    /// `Some`: that window's whole diff from the slot's tree, replacing the one before.
    pub window: Option<PolicyWindowId>,
    /// The slot's declaration it is for; another refuses a slot's patch (stale) and drops a
    /// window's.
    pub revision: u32,
    /// A window's patch: the [`UiStateNotice`] it answers; `None`: no answer.
    pub rebuild_id: Option<u32>,
}

/// One change of a tree.
#[derive(Clone, Debug, PartialEq)]
pub enum UiOp {
    /// The subtree whose root has this node's id, replaced by this one.
    Replace(UiNode),
    /// A node put among a parent's children.
    Insert(UiInsert),
    /// The subtree whose root has this id, taken away.
    Remove(UiNodeId),
    /// The whole style of one state of a node.
    SetStyle(UiSetStyle),
    /// A text node's text.
    SetText(UiSetText),
    /// The insets and their cases, both (a slot's patch only).
    SetInsets(UiSetInsets),
    /// A node's tracks, whole.
    SetMotion(UiSetMotion),
    /// A node's own fields, by its id; it must have no children (the node's own stay).
    UpdateNode(UiNode),
}

/// A node put among a parent's children.
#[derive(Clone, Debug, PartialEq)]
pub struct UiInsert {
    /// The parent.
    pub parent: UiNodeId,
    /// Where among its children; past the end: last.
    pub index: u32,
    /// The node.
    pub node: UiNode,
}

/// The whole style of one state of a node.
#[derive(Clone, Debug, PartialEq)]
pub struct UiSetStyle {
    /// The node.
    pub id: UiNodeId,
    /// Which state.
    pub state: UiStyleState,
    /// The style; `None`: the state has none (an empty base).
    pub style: Option<UiStyle>,
}

/// The states a node's style is set for.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiStyleState {
    /// [`UiNode::style`].
    Base,
    /// [`UiNode::hover`].
    Hover,
    /// [`UiNode::pressed`].
    Pressed,
}

/// A text node's text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UiSetText {
    /// The node.
    pub id: UiNodeId,
    /// Its text.
    pub text: UiText,
}

/// The insets of a decoration and their cases, both replaced.
#[derive(Clone, Debug, PartialEq)]
pub struct UiSetInsets {
    /// The insets.
    pub insets: UiInsets,
    /// Their cases.
    pub cases: Vec<UiInsetsCase>,
}

/// A node's tracks, whole.
#[derive(Clone, Debug, PartialEq)]
pub struct UiSetMotion {
    /// The node.
    pub id: UiNodeId,
    /// Its tracks; `None`: none.
    pub motion: Option<UiMotion>,
}

/// A click on a [`UiRole::Custom`] node ([`Event::Ui`](super::Event::Ui)).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct UiEvent {
    /// The slot.
    pub slot: UiSlotId,
    /// The window whose decoration it was.
    pub window: PolicyWindowId,
    /// The node.
    pub node: UiNodeId,
    /// What happened.
    pub kind: UiEventKind,
    /// `BTN_LEFT`, `BTN_RIGHT` or `BTN_MIDDLE`.
    pub button: u32,
    /// The slot's declaration it was on.
    pub revision: u32,
}

/// What happened on a node.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiEventKind {
    /// A button was pressed and released on it.
    Click,
}
