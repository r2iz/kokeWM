// SPDX-License-Identifier: GPL-3.0-or-later
//! A decoration's tree, checked against the caps and the rules of m6-plan 4.3 and 4.3a.
//!
//! | Refused ([`TreeError`]) when | |
//! |---|---|
//! | over [`MAX_NODES`] nodes, deeper than [`MAX_DEPTH`] | caps |
//! | a node of id 0, two nodes of one id | ids |
//! | children of a node that is no box | leaves |
//! | not exactly one client area; it or an ancestor has `present` | the client area |
//! | a literal over [`MAX_LITERAL`] bytes, the tree's over [`MAX_TREE_TEXT`], a font name over [`MAX_FONT_NAME`] | text |
//! | over [`MAX_ATOMS`] atoms, one atom twice, a pattern over [`MAX_PATTERN`] bytes | the space |
//! | over [`MAX_CASES`] cases or [`MAX_INSETS_CASES`] insets cases; a mask past the space; an insets case that other atoms than the window states split | cases |
//! | a style number that is NaN or infinite | numbers (refused, not clamped) |
//! | a gradient of stops not in [`STOPS`] or not ascending after their clamp to `0..=1`; over [`MAX_SHADOWS`] shadows of a style; over [`MAX_BACKDROP_NODES`] nodes with a backdrop in any of their styles | Aero |
//! | over [`MAX_TEXT_SHADOWS`] text shadows of a style | text |
//!
//! Numbers out of their range are clamped when the style is resolved ([`crate::Resolved`]);
//! the tracks, animations and bindings are the app's to check (m6-plan U5). A patch checks
//! each node and value it brings as it applies ([`crate::patch`]); what only the whole tree
//! shows (an id twice across it, the client area and `present` over it, the tree's text,
//! its backdrop nodes) is checked of the tree after it.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use crate::limits::{
    MAX_ATOMS, MAX_BACKDROP_NODES, MAX_CASES, MAX_DEPTH, MAX_FONT_NAME, MAX_INSET,
    MAX_INSETS_CASES, MAX_LITERAL, MAX_NODES, MAX_PATTERN, MAX_SHADOWS, MAX_TEXT_SHADOWS,
    MAX_TREE_TEXT, STOPS,
};
use crate::node::{Content, Node, NodeId, Text};
use crate::state::{Atom, Combination, Mask, StateSpace};
use crate::style::{Fill, FontFamily, Stop, Style};
use crate::walked::Walked;

/// The room a decoration keeps around its window, in whole logical px (`0..=256` each;
/// clamped).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Insets {
    /// Above.
    pub top: u32,
    /// Right.
    pub right: u32,
    /// Below.
    pub bottom: u32,
    /// Left.
    pub left: u32,
}

impl Insets {
    /// The same on every side.
    pub fn all(v: u32) -> Self {
        Self {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }

    fn clamped(self) -> Self {
        let c = |v: u32| v.min(MAX_INSET);
        Self {
            top: c(self.top),
            right: c(self.right),
            bottom: c(self.bottom),
            left: c(self.left),
        }
    }
}

/// Insets that apply in the combinations of a mask (window-state atoms only).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct InsetsCase {
    /// Where they apply.
    pub when: Mask,
    /// The insets.
    pub insets: Insets,
}

/// A decoration as declared: its insets, its state space and its tree.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decoration {
    /// The insets where no insets case holds.
    pub insets: Insets,
    /// The first that holds applies; at most 16.
    pub insets_cases: Vec<InsetsCase>,
    /// The atoms its masks are of.
    pub space: StateSpace,
    /// The tree, with exactly one client area.
    pub root: Node,
}

/// Why a tree (or a patch, which makes one) is refused.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum TreeError {
    /// More nodes than [`MAX_NODES`].
    #[error("{0} nodes, over {MAX_NODES}")]
    TooManyNodes(usize),
    /// Deeper than [`MAX_DEPTH`].
    #[error("deeper than {MAX_DEPTH}")]
    TooDeep,
    /// A node of id 0.
    #[error("a node of id 0")]
    ZeroId,
    /// Two nodes of one id.
    #[error("two nodes of id {0:?}")]
    DuplicateId(NodeId),
    /// Children of a node that is no box.
    #[error("node {0:?} has children and is no box")]
    ChildrenOfLeaf(NodeId),
    /// Not exactly one client area (a tree laid out alone: any).
    #[error("{0} client areas, not as many as its kind has")]
    ClientAreas(usize),
    /// The client area, or an ancestor of it, has `present`.
    #[error("node {0:?} holds the client area and has present")]
    PresentOverClientArea(NodeId),
    /// A literal text longer than [`MAX_LITERAL`].
    #[error("a text of {0} bytes, over {MAX_LITERAL}")]
    LiteralTooLong(usize),
    /// More literal text in the tree than [`MAX_TREE_TEXT`].
    #[error("{0} bytes of text, over {MAX_TREE_TEXT}")]
    TreeTextTooLong(usize),
    /// A font family name longer than [`MAX_FONT_NAME`].
    #[error("a font family name of {0} bytes, over {MAX_FONT_NAME}")]
    FontNameTooLong(usize),
    /// More atoms than [`MAX_ATOMS`].
    #[error("{0} atoms, over {MAX_ATOMS}")]
    TooManyAtoms(usize),
    /// One atom twice.
    #[error("an atom twice")]
    DuplicateAtom,
    /// A matcher's pattern longer than [`MAX_PATTERN`].
    #[error("a pattern of {0} bytes, over {MAX_PATTERN}")]
    PatternTooLong(usize),
    /// More cases of a node than [`MAX_CASES`].
    #[error("{0} cases, over {MAX_CASES}")]
    TooManyCases(usize),
    /// More insets cases than [`MAX_INSETS_CASES`].
    #[error("{0} insets cases, over {MAX_INSETS_CASES}")]
    TooManyInsetsCases(usize),
    /// A mask holds a combination past the space's.
    #[error("a mask past the space's {0} atoms")]
    MaskPastSpace(usize),
    /// An insets case's mask is split by an atom that is no window state.
    #[error("an insets case depends on an atom that is no window state")]
    InsetsOnOtherAtoms,
    /// A gradient of fewer or more stops than [`STOPS`].
    #[error("a gradient of {0} stops, not {min} to {max}", min = STOPS.start(), max = STOPS.end())]
    StopCount(usize),
    /// A gradient's stops not ascending (after their offsets' clamp to `0..=1`).
    #[error("a gradient's stops are not ascending")]
    StopsOutOfOrder,
    /// More shadows of a style than [`MAX_SHADOWS`].
    #[error("{0} shadows, over {MAX_SHADOWS}")]
    TooManyShadows(usize),
    /// More text shadows of a style than [`MAX_TEXT_SHADOWS`].
    #[error("{0} text shadows, over {MAX_TEXT_SHADOWS}")]
    TooManyTextShadows(usize),
    /// More nodes with a backdrop than [`MAX_BACKDROP_NODES`].
    #[error("{0} nodes with a backdrop, over {MAX_BACKDROP_NODES}")]
    BackdropNodes(usize),
    /// A number is NaN or infinite.
    #[error("{0} is not finite")]
    NotFinite(&'static str),
    /// More operations of a patch than [`crate::limits::MAX_OPS`].
    #[error("{0} operations, over {max}", max = crate::limits::MAX_OPS)]
    TooManyOps(usize),
    /// A patch removes the root.
    #[error("a patch removes the root")]
    RootRemoved,
    /// A window's patch sets the insets.
    #[error("a window's patch sets the insets")]
    InsetsOfWindow,
    /// An update of a node with children.
    #[error("an update of a node with children")]
    UpdateWithChildren,
    /// A text set on a node that is no text.
    #[error("a text set on node {0:?}, which is no text")]
    TextOfAnotherNode(NodeId),
}

/// One node of a [`Tree::walk`]: depth first, a parent before its children, children in
/// their order (the paint order).
#[derive(Copy, Clone, Debug)]
pub struct Visit<'a> {
    /// Its place in the walk.
    pub index: usize,
    /// The node (and its subtree).
    pub node: &'a Node,
    /// Its parent's place in the walk; `None`: the root.
    pub parent: Option<usize>,
    /// 1 for the root.
    pub depth: usize,
}

/// A checked decoration: a tree kokeWM can lay out, hit and draw.
#[derive(Clone)]
pub struct Tree {
    decoration: Decoration,
    len: usize,
    walked: Arc<Walked>,
    image_keys: Arc<BTreeSet<Vec<u8>>>,
}

impl PartialEq for Tree {
    fn eq(&self, other: &Self) -> bool {
        self.decoration == other.decoration
    }
}

impl std::fmt::Debug for Tree {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tree")
            .field("decoration", &self.decoration)
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

impl Tree {
    /// Checks `decoration` (the table of [`self`](crate::tree)).
    pub fn new(decoration: Decoration) -> Result<Self, TreeError> {
        let len = check(&decoration, 1)?;
        let walked = Arc::new(Walked::of(&decoration.root));
        let image_keys = Arc::new(image_keys(&decoration.root));
        Ok(Self {
            decoration,
            len,
            walked,
            image_keys,
        })
    }

    /// Checks `decoration` as a tree laid out alone, around no window (a cursor's look): the
    /// table of [`self`](crate::tree), but with no client area. Its root is laid out at the
    /// window's size with its insets, which such a tree sets to its own size and zero.
    pub fn standalone(decoration: Decoration) -> Result<Self, TreeError> {
        let len = check(&decoration, 0)?;
        let walked = Arc::new(Walked::of(&decoration.root));
        let image_keys = Arc::new(image_keys(&decoration.root));
        Ok(Self {
            decoration,
            len,
            walked,
            image_keys,
        })
    }

    /// Its nodes flattened in [`Self::walk`]'s order, made once with the check for every
    /// [`crate::Selection`] and [`crate::LayoutInput`] of the tree to read (C-16).
    pub(crate) fn walked(&self) -> &Arc<Walked> {
        &self.walked
    }

    /// The decoration it was made of.
    pub fn decoration(&self) -> &Decoration {
        &self.decoration
    }

    /// Its state space.
    pub fn space(&self) -> &StateSpace {
        &self.decoration.space
    }

    /// Its root.
    pub fn root(&self) -> &Node {
        &self.decoration.root
    }

    /// How many nodes it has.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether it has no node (never: a tree has its root).
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The insets of `combination`: the first insets case that holds, else the insets.
    pub fn insets(&self, combination: Combination) -> Insets {
        let d = &self.decoration;
        d.insets_cases
            .iter()
            .find(|case| case.when.holds(combination))
            .map_or(d.insets, |case| case.insets)
            .clamped()
    }

    /// Every node, depth first (a parent before its children).
    pub fn walk(&self) -> impl Iterator<Item = Visit<'_>> {
        walk(&self.decoration.root)
    }

    /// The node of `id`.
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.walk().map(|v| v.node).find(|n| n.id == id)
    }

    /// Whether it has a node of `id` (looked up, not walked).
    pub fn contains(&self, id: NodeId) -> bool {
        self.walked.index().contains_key(&id)
    }

    /// The image keys it names: its images', and its fills' in every style, pointer state and
    /// case (found once, as it is checked).
    pub fn image_keys(&self) -> &BTreeSet<Vec<u8>> {
        &self.image_keys
    }
}

fn image_keys(root: &Node) -> BTreeSet<Vec<u8>> {
    let mut keys = BTreeSet::new();
    for visit in walk(root) {
        let node = visit.node;
        if let Content::Image(key) = &node.content {
            keys.insert(key.clone());
        }
        let styles = [&node.style, &node.hover, &node.pressed]
            .into_iter()
            .chain(node.cases.iter().map(|c| &c.style));
        for style in styles {
            if let Some(Fill::Image(fill)) = &style.fill {
                keys.insert(fill.image_key.clone());
            }
        }
    }
    keys
}

pub(crate) fn walk(root: &Node) -> impl Iterator<Item = Visit<'_>> {
    let mut stack = vec![(root, None, 1)];
    let mut index = 0;
    std::iter::from_fn(move || {
        let (node, parent, depth) = stack.pop()?;
        let visit = Visit {
            index,
            node,
            parent,
            depth,
        };
        for child in node.children.iter().rev() {
            stack.push((child, Some(index), depth + 1));
        }
        index += 1;
        Some(visit)
    })
}

/// The tree's node count, or why it is refused: it has `client_areas` client areas.
fn check(decoration: &Decoration, client_areas_wanted: usize) -> Result<usize, TreeError> {
    let space = &decoration.space;
    check_space(space)?;
    let parts = Parts::of(space);
    parts.insets_cases(&decoration.insets_cases)?;
    let mut ids = HashSet::new();
    let mut text = 0usize;
    let mut client_areas = 0;
    let mut backdrops = 0;
    let mut len = 0;
    for visit in walk(&decoration.root) {
        len += 1;
        if visit.depth > MAX_DEPTH {
            return Err(TreeError::TooDeep);
        }
        if len > MAX_NODES {
            return Err(TreeError::TooManyNodes(walk(&decoration.root).count()));
        }
        let node = visit.node;
        parts.node(node)?;
        if !ids.insert(node.id) {
            return Err(TreeError::DuplicateId(node.id));
        }
        match &node.content {
            Content::ClientArea => client_areas += 1,
            Content::Text(Text::Literal(literal)) => text += literal.len(),
            _ => {}
        }
        if layers(node).any(|style| style.backdrop.is_some()) {
            backdrops += 1;
        }
    }
    if text > MAX_TREE_TEXT {
        return Err(TreeError::TreeTextTooLong(text));
    }
    if client_areas != client_areas_wanted {
        return Err(TreeError::ClientAreas(client_areas));
    }
    if backdrops > MAX_BACKDROP_NODES {
        return Err(TreeError::BackdropNodes(backdrops));
    }
    if let Some(id) = present_over_client_area(&decoration.root) {
        return Err(TreeError::PresentOverClientArea(id));
    }
    Ok(len)
}

fn check_space(space: &StateSpace) -> Result<(), TreeError> {
    if space.atoms.len() > MAX_ATOMS {
        return Err(TreeError::TooManyAtoms(space.atoms.len()));
    }
    for (i, atom) in space.atoms.iter().enumerate() {
        if space.atoms[..i].contains(atom) {
            return Err(TreeError::DuplicateAtom);
        }
        if let Atom::Matcher(m) = atom
            && m.pattern.len() > MAX_PATTERN
        {
            return Err(TreeError::PatternTooLong(m.pattern.len()));
        }
    }
    Ok(())
}

/// The checks of a tree's parts, each alone, in its (checked) state space: what
/// [`Tree::new`] checks of each node and value, so that a patch checks what each operation
/// brings as it applies (m6-plan 4.3a; K1's `check::Parts`).
pub(crate) struct Parts<'a> {
    space: &'a StateSpace,
}

impl<'a> Parts<'a> {
    /// The parts of trees of `space`.
    pub(crate) fn of(space: &'a StateSpace) -> Self {
        Self { space }
    }

    /// A subtree: each node as [`Parts::node`], and no id twice in it. It walks the whole
    /// subtree: its caller has measured it against the caps first.
    pub(crate) fn subtree(&self, root: &Node) -> Result<(), TreeError> {
        let mut ids = HashSet::new();
        for visit in walk(root) {
            self.node(visit.node)?;
            if !ids.insert(visit.node.id) {
                return Err(TreeError::DuplicateId(visit.node.id));
            }
        }
        Ok(())
    }

    /// A node's own fields: an id that is not 0, children only of a box, its text, its
    /// cases, its masks and its styles.
    pub(crate) fn node(&self, node: &Node) -> Result<(), TreeError> {
        if node.id.0 == 0 {
            return Err(TreeError::ZeroId);
        }
        if !node.children.is_empty() && node.content != Content::Box {
            return Err(TreeError::ChildrenOfLeaf(node.id));
        }
        if let Content::Text(text) = &node.content {
            self.text(text)?;
        }
        if node.cases.len() > MAX_CASES {
            return Err(TreeError::TooManyCases(node.cases.len()));
        }
        let atoms = self.space.atoms.len();
        let mut masks = node
            .present
            .iter()
            .chain(node.cases.iter().map(|c| &c.when));
        if masks.any(|m| m.past(atoms)) {
            return Err(TreeError::MaskPastSpace(atoms));
        }
        layers(node).try_for_each(|style| self.style(style))
    }

    /// A text node's text: a literal of at most [`MAX_LITERAL`] bytes.
    pub(crate) fn text(&self, text: &Text) -> Result<(), TreeError> {
        match text {
            Text::Literal(literal) if literal.len() > MAX_LITERAL => {
                Err(TreeError::LiteralTooLong(literal.len()))
            }
            _ => Ok(()),
        }
    }

    /// A style: its numbers finite, its font name, its stops, its shadows and its text
    /// shadows.
    pub(crate) fn style(&self, style: &Style) -> Result<(), TreeError> {
        if let Some(name) = style.first_not_finite() {
            return Err(TreeError::NotFinite(name));
        }
        if let Some(FontFamily::Name(name)) = &style.font_family
            && name.len() > MAX_FONT_NAME
        {
            return Err(TreeError::FontNameTooLong(name.len()));
        }
        if let Some(Fill::Gradient(gradient)) = &style.fill {
            if !STOPS.contains(&gradient.stops.len()) {
                return Err(TreeError::StopCount(gradient.stops.len()));
            }
            let offset = |stop: &Stop| stop.offset.clamp(0.0, 1.0);
            if gradient
                .stops
                .windows(2)
                .any(|w| offset(&w[1]) < offset(&w[0]))
            {
                return Err(TreeError::StopsOutOfOrder);
            }
        }
        if let Some(shadows) = &style.shadows
            && shadows.len() > MAX_SHADOWS
        {
            return Err(TreeError::TooManyShadows(shadows.len()));
        }
        if let Some(shadows) = &style.text_shadows
            && shadows.len() > MAX_TEXT_SHADOWS
        {
            return Err(TreeError::TooManyTextShadows(shadows.len()));
        }
        Ok(())
    }

    /// The insets cases: at most [`MAX_INSETS_CASES`], each of a mask in the space that
    /// only window states split.
    pub(crate) fn insets_cases(&self, cases: &[InsetsCase]) -> Result<(), TreeError> {
        if cases.len() > MAX_INSETS_CASES {
            return Err(TreeError::TooManyInsetsCases(cases.len()));
        }
        let atoms = self.space.atoms.len();
        let window_state = |a: &Atom| matches!(a, Atom::State(s) if s.is_window_state());
        for case in cases {
            if case.when.past(atoms) {
                return Err(TreeError::MaskPastSpace(atoms));
            }
            if !case.when.depends_only_on(self.space, window_state) {
                return Err(TreeError::InsetsOnOtherAtoms);
            }
        }
        Ok(())
    }
}

/// A node's styles: the base, hover, pressed and its cases'.
fn layers(node: &Node) -> impl Iterator<Item = &Style> {
    [&node.style, &node.hover, &node.pressed]
        .into_iter()
        .chain(node.cases.iter().map(|c| &c.style))
}

/// The first node on the way from the root to the client area that has `present`.
fn present_over_client_area(node: &Node) -> Option<NodeId> {
    fn holds_client_area(node: &Node) -> bool {
        node.content == Content::ClientArea || node.children.iter().any(holds_client_area)
    }
    if !holds_client_area(node) {
        return None;
    }
    if node.present.is_some() {
        return Some(node.id);
    }
    node.children.iter().find_map(present_over_client_area)
}
