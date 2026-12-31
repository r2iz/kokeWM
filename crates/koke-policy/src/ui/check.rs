// SPDX-License-Identifier: GPL-3.0-or-later
//! One decoration, checked against the caps of [`super::limits`] and the rules of m6-plan
//! 4.3 and 4.3a, with its numbers clamped to their ranges. NaN and infinities refuse it.
//! `Parts` holds the same checks of one node or value alone, for a patch's operations
//! ([`super::patch`]).
//!
//! | What | Refused | Clamped |
//! |---|---|---|
//! | the tree | over [`MAX_NODES`] nodes or [`MAX_DEPTH`] deep; an id 0 or twice; children of a node that is no box; not exactly one client area; `present` on it or an ancestor; over [`MAX_BACKDROP_NODES`] nodes with a backdrop | `edge_band` to 0..=32 |
//! | texts | a literal over [`MAX_LITERAL`] bytes, the slot's over [`MAX_SLOT_TEXT`]; a font name over [`MAX_FONT_NAME`] | |
//! | the state space | over [`MAX_ATOMS`] atoms, or [`MAX_REBUILD_ATOMS`] rebuild atoms; an atom twice (in the space and the rebuild atoms too); a pattern over [`MAX_PATTERN`] bytes; the captured state (version 5) among the rebuild atoms | |
//! | masks (`present`, `cases`, `insets_cases`) | not 32 bytes; a combination past the space's; over [`MAX_CASES`] cases or [`MAX_INSETS_CASES`] insets cases; an insets case that depends on an atom that is no window state | the insets to 0..=256 |
//! | layout | | px 0..=4096 (gap, padding, margin too), fractions 0..=1, grow and shrink 0..=64 |
//! | look | | border width and corner radius 0..=1024, opacity 0..=1 |
//! | text | | size 4..=256, weight 100..=900 |
//! | transform | | offset -256..=256, scale 0..=4, rotation -3600..=3600, origin 0..=1 |
//! | Aero | stops not in [`STOPS`] or not ascending (after their clamp); over [`MAX_SHADOWS`] shadows | stops' offsets and image opacity 0..=1, radial radius 0..=4, center 0..=1, blur 0..=64, saturation 0..=2, shadow radius and spread 0..=256, offsets -256..=256 |
//! | motion | over [`MAX_TRACKS`] tracks of a node or [`MAX_SLOT_TRACKS`] of the slot; segments not in [`SEGMENTS`]; a track of two properties; two tracks of one node, one trigger and one property; `repeat` 0; a track over [`MAX_TRACK_MS`] in all (after the clamps); a curve kokeWM cannot follow | waits and moves to 0..=5000 ms, `repeat` to 1..=16, the values as the transform's (opacity 0..=1) |
//! | animations | two of one property; a curve kokeWM cannot follow | spring response 0.05..=5 s, damping fraction 0.1..=2; a timed one's duration to 5000 ms |
//! | bindings | over [`MAX_BINDINGS`] of a node or [`MAX_SLOT_BINDINGS`] of the slot; over [`MAX_STAGES`] stages; two of one target; a map of `in0 == in1`, a clamp of `min > max`, a rubber band of `min > max` or `range <= 0`; the angle (version 5) outside a live cursor's tree; a chase or a spin back (version 5) off the angle, a spin back of the pointer's angle, milliseconds per degree without a spin back (these rules before the chase's and spin back's numbers); a curve kokeWM cannot follow | a chase as an animation; a spin back's duration to 5000 ms, its milliseconds per degree to 0..=[`MAX_SPIN_BACK_MS_PER_DEGREE`] |
//! | text shadows (version 5) | over [`MAX_TEXT_SHADOWS`] | radius 0..=[`MAX_TEXT_SHADOW_RADIUS`], spread 0..=[`MAX_TEXT_SHADOW_SPREAD`], offsets ±[`MAX_TEXT_SHADOW_OFFSET`] |
//!
//! A live cursor's tree (version 5; m8-stage5-freeze 1.4, [`cursor_tree`]) has no hover style,
//! no HOVER_ENTER, HOVER_LEAVE, FOCUS_GAIN or FOCUS_LOSS track, no binding of a window's drag
//! or resize or of the pointer's X, Y or LENGTH; its angle drives the rotation alone, through
//! maps of slope 1 or -1 alone.

use std::collections::{BTreeSet, HashSet};
use std::ops::RangeInclusive;

use super::InvalidUi;
use super::limits::{
    MAX_ATOMS, MAX_BACKDROP_NODES, MAX_BINDINGS, MAX_CASES, MAX_CURSOR_NODES, MAX_DEPTH,
    MAX_EDGE_BAND, MAX_FONT_NAME, MAX_INSET, MAX_INSETS_CASES, MAX_LITERAL, MAX_NODES,
    MAX_OVERLAY_NODES, MAX_PATTERN, MAX_REBUILD_ATOMS, MAX_REPEAT, MAX_SEGMENT_MS, MAX_SHADOWS,
    MAX_SLOT_BINDINGS, MAX_SLOT_TEXT, MAX_SLOT_TRACKS, MAX_SPIN_BACK_MS_PER_DEGREE, MAX_STAGES,
    MAX_TEXT_SHADOW_OFFSET, MAX_TEXT_SHADOW_RADIUS, MAX_TEXT_SHADOW_SPREAD, MAX_TEXT_SHADOWS,
    MAX_TRACK_MS, MAX_TRACKS, SEGMENTS, STOPS, UiCounts,
};
use crate::contract::ui::{
    UiAnimation, UiAtom, UiBackdrop, UiBindTarget, UiBinding, UiCase, UiContent, UiDecoration,
    UiEdges, UiFill, UiFontFamily, UiGradientShape, UiInputComponent, UiInsets, UiInsetsCase,
    UiInteraction, UiLength, UiMask, UiMotion, UiMotionValue, UiNode, UiNodeId, UiOrigin,
    UiPropertyAnimation, UiShadow, UiStage, UiStateAtom, UiStyle, UiText, UiTextShadow, UiTrack,
    UiTrigger, UiVec2,
};
use crate::contract::{AnimationSpec, Curve};
use crate::transition::{self, MAX_DURATION_MS};

/// A decoration kokeWM takes, and what it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckedDecoration {
    /// The decoration, its numbers clamped.
    pub decoration: UiDecoration,
    /// How much of each kind it holds.
    pub counts: UiCounts,
    /// The keys of the images it names.
    pub images: Vec<Vec<u8>>,
}

/// Checks `decoration`.
pub fn decoration(decoration: UiDecoration) -> Result<CheckedDecoration, InvalidUi> {
    let UiDecoration {
        window_match,
        insets,
        root,
        space,
        insets_cases,
        default_package,
        rebuild_on,
    } = decoration;
    let atoms = space.as_ref().map_or(&[][..], |s| &s.atoms[..]);
    if atoms.len() > MAX_ATOMS {
        return Err(InvalidUi::TooManyAtoms(atoms.len()));
    }
    let rebuild_atoms = rebuild_on.as_ref().map_or(&[][..], |r| &r.atoms[..]);
    if rebuild_atoms.len() > MAX_REBUILD_ATOMS {
        return Err(InvalidUi::TooManyRebuildAtoms(rebuild_atoms.len()));
    }
    let mut seen = HashSet::new();
    for atom in atoms.iter().chain(rebuild_atoms) {
        if let UiAtom::Matcher(matcher) = atom
            && matcher.pattern.len() > MAX_PATTERN
        {
            return Err(InvalidUi::PatternTooLong(matcher.pattern.len()));
        }
        if !seen.insert(atom) {
            return Err(InvalidUi::DuplicateAtom);
        }
    }
    if rebuild_atoms.contains(&UiAtom::State(UiStateAtom::Captured)) {
        return Err(InvalidUi::CapturedRebuilt);
    }
    let space_of = Space::of(atoms);
    let insets_cases = space_of.insets_cases(insets_cases)?;
    let mut walk = Walk::new(&space_of, TreeKind::Decoration);
    let (root, _) = walk.node(root, 1)?;
    if walk.client_areas != 1 {
        return Err(InvalidUi::ClientAreas(walk.client_areas));
    }
    if walk.backdrops > MAX_BACKDROP_NODES {
        return Err(InvalidUi::BackdropNodes(walk.backdrops));
    }
    if walk.counts.text > MAX_SLOT_TEXT {
        return Err(InvalidUi::SlotTextTooLong(walk.counts.text));
    }
    if walk.counts.tracks > MAX_SLOT_TRACKS {
        return Err(InvalidUi::SlotTracks(walk.counts.tracks));
    }
    if walk.counts.bindings > MAX_SLOT_BINDINGS {
        return Err(InvalidUi::SlotBindings(walk.counts.bindings));
    }
    Ok(CheckedDecoration {
        decoration: UiDecoration {
            window_match,
            insets: insets.map(clamped_insets),
            root,
            space,
            insets_cases,
            default_package,
            rebuild_on,
        },
        counts: walk.counts,
        images: walk.images,
    })
}

/// A decoration cursor's tree (version 3; [`crate::cursor`]), checked as a decoration's tree is
/// in a space of no atoms, with its numbers clamped, and the keys of the images it names. It has
/// at most [`MAX_CURSOR_NODES`] nodes, and no client area, role, resize edges, backdrop, or
/// window app icon. A `live` one (version 5) holds the rules of a live cursor's tree too (the module's last
/// paragraph).
pub fn cursor_tree(root: UiNode, live: bool) -> Result<(UiNode, Vec<Vec<u8>>), InvalidUi> {
    fn roles(node: &UiNode) -> bool {
        node.role.is_some() || node.edges.is_some() || node.children.iter().any(roles)
    }
    if roles(&root) {
        return Err(InvalidUi::NoCursorTree("a role or resize edges"));
    }
    let space = Space::of(&[]);
    let kind = if live {
        TreeKind::LiveCursor
    } else {
        TreeKind::Cursor
    };
    let mut walk = Walk::new(&space, kind);
    let (root, _) = walk.node(root, 1)?;
    if walk.counts.nodes > MAX_CURSOR_NODES {
        return Err(InvalidUi::NoCursorTree("too many nodes"));
    }
    if walk.client_areas != 0 {
        return Err(InvalidUi::NoCursorTree("a client area"));
    }
    if walk.backdrops != 0 {
        return Err(InvalidUi::NoCursorTree("a backdrop"));
    }
    if walk.counts.text > MAX_SLOT_TEXT {
        return Err(InvalidUi::SlotTextTooLong(walk.counts.text));
    }
    if walk.counts.tracks > MAX_SLOT_TRACKS {
        return Err(InvalidUi::SlotTracks(walk.counts.tracks));
    }
    if walk.counts.bindings > MAX_SLOT_BINDINGS {
        return Err(InvalidUi::SlotBindings(walk.counts.bindings));
    }
    Ok((root, walk.images))
}

/// An overlay's tree (version 8; [`crate::overlay`]), checked as a decoration's tree is in a
/// space of no atoms, with its numbers clamped, and the keys of the images it names. It has at
/// most [`MAX_OVERLAY_NODES`] nodes, and nothing that reads an input (a role, resize edges, a
/// hover or pressed style, a binding, a track of another trigger than APPEAR), a window (a client
/// area, its title, app id or icon) or what lies under it (a backdrop, a shader fill).
pub fn overlay_tree(root: UiNode) -> Result<(UiNode, Vec<Vec<u8>>), InvalidUi> {
    fn foreign(node: &UiNode) -> Option<&'static str> {
        let appears = |motion: &UiMotion| {
            (motion.tracks.iter()).all(|track| track.trigger == UiTrigger::Appear)
        };
        let shaded = |style: &UiStyle| matches!(style.fill, Some(UiFill::Shader(_)));
        let styles = || node.style.iter().chain(node.cases.iter().map(|c| &c.style));
        if node.role.is_some() || node.edges.is_some() {
            Some("a role or resize edges")
        } else if node.hover.is_some() || node.pressed.is_some() {
            Some("a hover or pressed style")
        } else if !node.bindings.is_empty() {
            Some("a binding")
        } else if !node.motion.iter().all(appears) {
            Some("a track of another trigger than APPEAR")
        } else if styles().any(|style| style.backdrop.is_some()) {
            Some("a backdrop")
        } else if styles().any(shaded) {
            Some("a shader fill")
        } else {
            match node.content {
                UiContent::ClientArea => Some("a client area"),
                UiContent::WindowAppIcon => Some("a window's app icon"),
                UiContent::Text(UiText::WindowTitle | UiText::WindowAppId) => {
                    Some("a window's title or app id")
                }
                _ => node.children.iter().find_map(foreign),
            }
        }
    }
    let space = Space::of(&[]);
    let mut walk = Walk::new(&space, TreeKind::Overlay);
    let (root, _) = walk.node(root, 1)?;
    // Past the walk, whose depth and count bound this one's.
    if let Some(what) = foreign(&root) {
        return Err(InvalidUi::NoOverlayTree(what));
    }
    if walk.counts.nodes > MAX_OVERLAY_NODES {
        return Err(InvalidUi::NoOverlayTree("too many nodes"));
    }
    if walk.counts.text > MAX_SLOT_TEXT {
        return Err(InvalidUi::SlotTextTooLong(walk.counts.text));
    }
    Ok((root, walk.images))
}

/// The checks of a decoration's parts, each alone, in the decoration's state space: what
/// [`decoration`] checks of each node and value, so that a patch checks what each operation
/// brings (m6-plan 4.3a). What only the whole tree shows (an id twice across it, its client
/// areas, `present` over a client area of another subtree, its sums of text, tracks and
/// bindings, its backdrops) is [`decoration`]'s, after the last operation.
pub(super) struct Parts {
    space: Space,
}

impl Parts {
    /// The parts of trees of `decoration`'s state space.
    pub(super) fn of(decoration: &UiDecoration) -> Result<Self, InvalidUi> {
        let atoms = decoration.space.as_ref().map_or(&[][..], |s| &s.atoms[..]);
        if atoms.len() > MAX_ATOMS {
            return Err(InvalidUi::TooManyAtoms(atoms.len()));
        }
        Ok(Self {
            space: Space::of(atoms),
        })
    }

    /// `node`'s subtree, its root at `depth` of the tree, checked and clamped.
    pub(super) fn subtree(&self, node: UiNode, depth: usize) -> Result<UiNode, InvalidUi> {
        Ok(Walk::new(&self.space, TreeKind::Decoration)
            .node(node, depth)?
            .0)
    }

    /// A state's style, checked and clamped.
    pub(super) fn style(&self, style: UiStyle) -> Result<UiStyle, InvalidUi> {
        Paint::default().style(style, &mut Vec::new())
    }

    /// A text node's text, checked.
    pub(super) fn text(&self, text: UiText) -> Result<UiText, InvalidUi> {
        literal_bytes(&text)?;
        Ok(text)
    }

    /// A node's motion, checked and clamped.
    pub(super) fn motion(&self, motion: UiMotion) -> Result<UiMotion, InvalidUi> {
        motion_of(motion)
    }

    /// The insets cases, checked and clamped.
    pub(super) fn insets_cases(
        &self,
        cases: Vec<UiInsetsCase>,
    ) -> Result<Vec<UiInsetsCase>, InvalidUi> {
        self.space.insets_cases(cases)
    }
}

/// The insets clamped to [`MAX_INSET`].
fn clamped_insets(insets: UiInsets) -> UiInsets {
    UiInsets {
        top: insets.top.min(MAX_INSET),
        right: insets.right.min(MAX_INSET),
        bottom: insets.bottom.min(MAX_INSET),
        left: insets.left.min(MAX_INSET),
    }
}

/// A slot's space of combinations.
struct Space {
    /// 2 to the number of atoms.
    combinations: usize,
    /// For each atom, whether it is a window state.
    window_states: Vec<bool>,
}

impl Space {
    /// The space of `atoms` (at most [`MAX_ATOMS`] of them).
    fn of(atoms: &[UiAtom]) -> Self {
        Self {
            combinations: 1 << atoms.len(),
            window_states: atoms
                .iter()
                .map(|a| matches!(a, UiAtom::State(s) if s.is_window_state()))
                .collect(),
        }
    }

    /// `cases`, a decoration's insets cases, checked and clamped.
    fn insets_cases(&self, cases: Vec<UiInsetsCase>) -> Result<Vec<UiInsetsCase>, InvalidUi> {
        if cases.len() > MAX_INSETS_CASES {
            return Err(InvalidUi::TooManyInsetsCases(cases.len()));
        }
        cases
            .into_iter()
            .map(|UiInsetsCase { when, insets }| {
                self.mask(&when)?;
                if !self.on_window_states(&when) {
                    return Err(InvalidUi::InsetsOnOtherAtoms);
                }
                Ok(UiInsetsCase {
                    when,
                    insets: clamped_insets(insets),
                })
            })
            .collect()
    }

    /// Checks that `mask` is of 32 bytes and holds no combination past the space's.
    fn mask(&self, mask: &UiMask) -> Result<(), InvalidUi> {
        if mask.bits.len() != UiMask::BYTES {
            return Err(InvalidUi::MaskLength(mask.bits.len()));
        }
        match (self.combinations..UiMask::BYTES * 8).find(|&c| mask.holds(c)) {
            Some(past) => Err(InvalidUi::MaskPastSpace(past)),
            None => Ok(()),
        }
    }

    /// Whether `mask` holds a combination with each of the values of every atom that is no
    /// window state, or with none.
    fn on_window_states(&self, mask: &UiMask) -> bool {
        self.window_states
            .iter()
            .enumerate()
            .filter(|(_, window_state)| !**window_state)
            .all(|(atom, _)| {
                (0..self.combinations)
                    .filter(|c| c & (1 << atom) == 0)
                    .all(|c| mask.holds(c) == mask.holds(c | 1 << atom))
            })
    }
}

/// What a tree is, for the rules that differ by it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum TreeKind {
    /// A decoration's.
    Decoration,
    /// A cursor's, drawn at rest.
    Cursor,
    /// A live cursor's (version 5).
    LiveCursor,
    /// An overlay's (version 8).
    Overlay,
}

/// Why an angle is refused outside a live cursor's tree (an effect's binding too).
pub(crate) const ANGLE_OUTSIDE_LIVE_CURSOR: &str = "outside a live cursor's tree";

/// The walk of a tree: what it found so far.
struct Walk<'a> {
    space: &'a Space,
    kind: TreeKind,
    ids: BTreeSet<UiNodeId>,
    counts: UiCounts,
    images: Vec<Vec<u8>>,
    client_areas: usize,
    backdrops: usize,
}

impl<'a> Walk<'a> {
    fn new(space: &'a Space, kind: TreeKind) -> Self {
        Self {
            space,
            kind,
            ids: BTreeSet::new(),
            counts: UiCounts::default(),
            images: Vec::new(),
            client_areas: 0,
            backdrops: 0,
        }
    }

    /// `node`, at `depth`, checked with its subtree; and whether the client area is in it.
    fn node(&mut self, node: UiNode, depth: usize) -> Result<(UiNode, bool), InvalidUi> {
        let UiNode {
            id,
            role,
            edges,
            children,
            content,
            style,
            hover,
            pressed,
            edge_band,
            motion,
            cases,
            present,
            animation,
            animations,
            bindings,
        } = node;
        if depth > MAX_DEPTH {
            return Err(InvalidUi::TooDeep);
        }
        self.counts.nodes += 1;
        if self.counts.nodes > MAX_NODES {
            return Err(InvalidUi::TooManyNodes(self.counts.nodes));
        }
        if id.0 == 0 {
            return Err(InvalidUi::ZeroId);
        }
        if !self.ids.insert(id) {
            return Err(InvalidUi::DuplicateId(id));
        }
        if !children.is_empty() && content != UiContent::Box {
            return Err(InvalidUi::ChildrenOfLeaf(id));
        }
        match &content {
            UiContent::Text(text) => self.counts.text += literal_bytes(text)?,
            UiContent::ImageKey(key) => self.images.push(key.clone()),
            UiContent::ClientArea => self.client_areas += 1,
            UiContent::WindowAppIcon
                if matches!(self.kind, TreeKind::Cursor | TreeKind::LiveCursor) =>
            {
                return Err(InvalidUi::NoCursorTree("a window's app icon"));
            }
            UiContent::Box | UiContent::Icon(_) | UiContent::WindowAppIcon => {}
        }
        if let Some(present) = &present {
            self.space.mask(present)?;
        }
        if cases.len() > MAX_CASES {
            return Err(InvalidUi::TooManyCases(cases.len()));
        }
        if self.kind == TreeKind::LiveCursor && hover.is_some() {
            return Err(InvalidUi::LiveCursor("a hover style"));
        }
        self.counts.cases += cases.len();
        let mut paint = Paint::default();
        let style = style
            .map(|s| paint.style(s, &mut self.images))
            .transpose()?;
        let hover = hover
            .map(|s| paint.style(s, &mut self.images))
            .transpose()?;
        let pressed = pressed
            .map(|s| paint.style(s, &mut self.images))
            .transpose()?;
        let cases = cases
            .into_iter()
            .map(|UiCase { when, style }| {
                self.space.mask(&when)?;
                Ok(UiCase {
                    when,
                    style: paint.style(style, &mut self.images)?,
                })
            })
            .collect::<Result<_, InvalidUi>>()?;
        self.counts.aero_nodes += usize::from(paint.aero);
        self.backdrops += usize::from(paint.backdrop);
        let motion = motion.map(|m| self.motion(m)).transpose()?;
        let animation = animation.map(animation_of).transpose()?;
        let animations = animations_of(animations)?;
        let bindings = self.bindings(bindings)?;
        let mut holds_client = content == UiContent::ClientArea;
        let mut checked_children = Vec::with_capacity(children.len());
        for child in children {
            let (child, holds) = self.node(child, depth + 1)?;
            holds_client |= holds;
            checked_children.push(child);
        }
        let children = checked_children;
        if holds_client && present.is_some() {
            return Err(InvalidUi::PresentOverClientArea(id));
        }
        Ok((
            UiNode {
                id,
                role,
                edges,
                children,
                content,
                style,
                hover,
                pressed,
                edge_band: edge_band.map(|band| band.min(MAX_EDGE_BAND)),
                motion,
                cases,
                present,
                animation,
                animations,
                bindings,
            },
            holds_client,
        ))
    }

    fn motion(&mut self, motion: UiMotion) -> Result<UiMotion, InvalidUi> {
        let hovers = |t: &UiTrack| {
            matches!(
                t.trigger,
                UiTrigger::HoverEnter
                    | UiTrigger::HoverLeave
                    | UiTrigger::FocusGain
                    | UiTrigger::FocusLoss
            )
        };
        if self.kind == TreeKind::LiveCursor && motion.tracks.iter().any(hovers) {
            return Err(InvalidUi::LiveCursor("a hover or focus track"));
        }
        let motion = motion_of(motion)?;
        self.counts.tracks += motion.tracks.len();
        self.counts.segments += motion
            .tracks
            .iter()
            .map(|t| t.segments.len())
            .sum::<usize>();
        Ok(motion)
    }

    /// The bindings checked in order, each by its stages' numbers, then the rules of this kind
    /// of tree and its chase's and spin back's, then their numbers (clamped).
    fn bindings(&mut self, bindings: Vec<UiBinding>) -> Result<Vec<UiBinding>, InvalidUi> {
        if bindings.len() > MAX_BINDINGS {
            return Err(InvalidUi::TooManyBindings(bindings.len()));
        }
        let mut targets = HashSet::new();
        let bindings = bindings
            .into_iter()
            .map(|binding| {
                if !targets.insert(binding.target) {
                    return Err(InvalidUi::TargetTwice(binding.target));
                }
                if binding.stages.len() > MAX_STAGES {
                    return Err(InvalidUi::TooManyStages(binding.stages.len()));
                }
                for stage in &binding.stages {
                    stage_of(stage)?;
                }
                self.binding_of_its_tree(&binding)?;
                turning_of(binding)
            })
            .collect::<Result<Vec<_>, InvalidUi>>()?;
        self.counts.bindings += bindings.len();
        Ok(bindings)
    }

    /// `binding` against the rules of this kind of tree (the angle's, and a live cursor's), then
    /// those of its chase and spin back (version 5): an ANGLE binding's alone, a spin back not
    /// of the pointer's angle, milliseconds per degree with a spin back alone.
    fn binding_of_its_tree(&self, binding: &UiBinding) -> Result<(), InvalidUi> {
        let live = self.kind == TreeKind::LiveCursor;
        if binding.component == UiInputComponent::Angle {
            if !live {
                return Err(InvalidUi::Angle(ANGLE_OUTSIDE_LIVE_CURSOR));
            }
            if binding.target != UiBindTarget::Rotation {
                return Err(InvalidUi::Angle(
                    "that drives another target than the rotation",
                ));
            }
            if !binding.stages.iter().all(of_slope_one) {
                return Err(InvalidUi::Angle(
                    "through a stage other than a map of slope 1 or -1",
                ));
            }
        }
        if live {
            match (binding.source, binding.component) {
                (UiInteraction::WindowDrag | UiInteraction::WindowResize, _) => {
                    return Err(InvalidUi::LiveCursor(
                        "a binding of a window's drag or resize",
                    ));
                }
                (
                    UiInteraction::Pointer,
                    UiInputComponent::X | UiInputComponent::Y | UiInputComponent::Length,
                ) => {
                    return Err(InvalidUi::LiveCursor(
                        "a binding of the pointer's X, Y or LENGTH",
                    ));
                }
                _ => {}
            }
        }
        let turns = binding.chase.is_some() || binding.spin_back.is_some();
        if turns && binding.component != UiInputComponent::Angle {
            return Err(InvalidUi::Turning(TURNING_OFF_THE_ANGLE));
        }
        if binding.spin_back.is_some() && binding.source == UiInteraction::Pointer {
            return Err(InvalidUi::Turning(SPIN_BACK_OF_THE_POINTER));
        }
        if binding.spin_back.is_none() && binding.spin_back_ms_per_degree != 0.0 {
            return Err(InvalidUi::Turning(DEGREES_WITHOUT_SPIN_BACK));
        }
        Ok(())
    }
}

/// Why a chase or a spin back is refused off an ANGLE binding (judgment-log 132.2).
const TURNING_OFF_THE_ANGLE: &str = "a chase or a spin back but no angle";
/// Why a spin back is refused on the pointer's angle, whose source never ends in a live
/// cursor's tree (m8-stage5-freeze 1.4).
const SPIN_BACK_OF_THE_POINTER: &str = "a spin back of the pointer's angle";
/// Why milliseconds per degree are refused without a spin back.
const DEGREES_WITHOUT_SPIN_BACK: &str = "milliseconds per degree but no spin back";

/// `binding`'s chase clamped as a node's animation is, its spin back's duration to
/// [`MAX_DURATION_MS`] (its curve checked, the rest of the spec kept unread) and, with a spin
/// back, its milliseconds per degree to 0..=[`MAX_SPIN_BACK_MS_PER_DEGREE`]; NaN and
/// infinities refuse it.
fn turning_of(binding: UiBinding) -> Result<UiBinding, InvalidUi> {
    let chase = binding.chase.map(animation_of).transpose()?;
    let spin_back = binding
        .spin_back
        .map(|spec| {
            Ok::<_, InvalidUi>(AnimationSpec {
                duration_ms: spec.duration_ms.min(MAX_DURATION_MS),
                curve: curve_of(spec.curve)?,
                ..spec
            })
        })
        .transpose()?;
    let spin_back_ms_per_degree = if spin_back.is_some() {
        clamp(
            binding.spin_back_ms_per_degree,
            0.0..=MAX_SPIN_BACK_MS_PER_DEGREE,
            "a spin back's milliseconds per degree",
        )?
    } else {
        binding.spin_back_ms_per_degree
    };
    Ok(UiBinding {
        chase,
        spin_back,
        spin_back_ms_per_degree,
        ..binding
    })
}

/// Whether `stage` is a map of slope 1 or -1 (the angle's unwrapping holds through it alone;
/// m8-stage5-freeze 1.4): `|out1 - out0| == |in1 - in0|`, exactly.
fn of_slope_one(stage: &UiStage) -> bool {
    match stage {
        UiStage::Map(m) => {
            let run = f64::from(m.in1) - f64::from(m.in0);
            let rise = f64::from(m.out1) - f64::from(m.out0);
            rise.abs() == run.abs()
        }
        UiStage::Clamp(_) | UiStage::Rubber(_) => false,
    }
}

/// The bytes of literal text of `text` (0 for the window's title or app id).
fn literal_bytes(text: &UiText) -> Result<usize, InvalidUi> {
    match text {
        UiText::Literal(literal) if literal.len() > MAX_LITERAL => {
            Err(InvalidUi::LiteralTooLong(literal.len()))
        }
        UiText::Literal(literal) => Ok(literal.len()),
        UiText::WindowTitle | UiText::WindowAppId => Ok(0),
    }
}

/// A node's motion checked and clamped.
fn motion_of(UiMotion { tracks }: UiMotion) -> Result<UiMotion, InvalidUi> {
    if tracks.len() > MAX_TRACKS {
        return Err(InvalidUi::TooManyTracks(tracks.len()));
    }
    let mut moved = HashSet::new();
    let tracks = tracks
        .into_iter()
        .map(|t| {
            let (track, property) = track_of(t)?;
            if !moved.insert((track.trigger, property)) {
                return Err(InvalidUi::SameTriggerTwice);
            }
            Ok(track)
        })
        .collect::<Result<_, _>>()?;
    Ok(UiMotion { tracks })
}

/// What a node's styles paint, over all of them.
#[derive(Default)]
struct Paint {
    /// A backdrop, a gradient or an image fill.
    aero: bool,
    /// A backdrop.
    backdrop: bool,
}

impl Paint {
    /// `style` checked and clamped; the images it names go into `images`.
    fn style(&mut self, style: UiStyle, images: &mut Vec<Vec<u8>>) -> Result<UiStyle, InvalidUi> {
        let UiStyle {
            direction,
            align_items,
            justify_content,
            gap,
            padding,
            margin,
            width,
            height,
            min_width,
            min_height,
            max_width,
            max_height,
            grow,
            shrink,
            border_width,
            border_color,
            corner_radius,
            opacity,
            font_family,
            font_size,
            font_weight,
            color,
            text_align,
            overflow,
            text_shadows,
            offset,
            scale,
            rotation,
            origin,
            fill,
            backdrop,
            shadows,
            blend,
        } = style;
        if let Some(UiFontFamily::Name(name)) = &font_family
            && name.len() > MAX_FONT_NAME
        {
            return Err(InvalidUi::FontNameTooLong(name.len()));
        }
        let fill = fill.map(|f| self.fill(f, images)).transpose()?;
        if backdrop.is_some() {
            self.aero = true;
            self.backdrop = true;
        }
        let shadows = shadows
            .map(|items| {
                if items.len() > MAX_SHADOWS {
                    return Err(InvalidUi::TooManyShadows(items.len()));
                }
                items.into_iter().map(shadow_of).collect()
            })
            .transpose()?;
        let text_shadows = text_shadows
            .map(|items| {
                if items.len() > MAX_TEXT_SHADOWS {
                    return Err(InvalidUi::TooManyTextShadows(items.len()));
                }
                items.into_iter().map(text_shadow_of).collect()
            })
            .transpose()?;
        Ok(UiStyle {
            direction,
            align_items,
            justify_content,
            gap: px(gap, "gap")?,
            padding: padding.map(|e| edges_of(e, "padding")).transpose()?,
            margin: margin.map(|e| edges_of(e, "margin")).transpose()?,
            width: length(width, "width")?,
            height: length(height, "height")?,
            min_width: length(min_width, "min_width")?,
            min_height: length(min_height, "min_height")?,
            max_width: length(max_width, "max_width")?,
            max_height: length(max_height, "max_height")?,
            grow: within(grow, 0.0..=64.0, "grow")?,
            shrink: within(shrink, 0.0..=64.0, "shrink")?,
            border_width: within(border_width, 0.0..=1024.0, "border_width")?,
            border_color,
            corner_radius: within(corner_radius, 0.0..=1024.0, "corner_radius")?,
            opacity: within(opacity, 0.0..=1.0, "opacity")?,
            font_family,
            font_size: within(font_size, 4.0..=256.0, "font_size")?,
            font_weight: font_weight.map(|w| w.clamp(100, 900)),
            color,
            text_align,
            overflow,
            text_shadows,
            offset: offset.map(|v| vec2(v, OFFSET, "offset")).transpose()?,
            scale: scale.map(|v| vec2(v, SCALE, "scale")).transpose()?,
            rotation: within(rotation, ROTATION, "rotation")?,
            origin: origin.map(|o| origin_of(o, "origin")).transpose()?,
            fill,
            backdrop: backdrop.map(backdrop_of).transpose()?,
            shadows,
            blend,
        })
    }

    fn fill(&mut self, fill: UiFill, images: &mut Vec<Vec<u8>>) -> Result<UiFill, InvalidUi> {
        Ok(match fill {
            UiFill::Solid(color) => UiFill::Solid(color),
            UiFill::Gradient(mut gradient) => {
                self.aero = true;
                if !STOPS.contains(&gradient.stops.len()) {
                    return Err(InvalidUi::Stops(gradient.stops.len()));
                }
                for stop in &mut gradient.stops {
                    stop.offset = clamp(stop.offset, 0.0..=1.0, "a stop's offset")?;
                }
                if gradient.stops.windows(2).any(|w| w[1].offset < w[0].offset) {
                    return Err(InvalidUi::StopsOutOfOrder);
                }
                gradient.shape = gradient
                    .shape
                    .map(|shape| -> Result<_, InvalidUi> {
                        Ok(match shape {
                            UiGradientShape::LinearDegrees(degrees) => {
                                UiGradientShape::LinearDegrees(finite(degrees, "linear_degrees")?)
                            }
                            UiGradientShape::Radial(mut radial) => {
                                radial.center = radial
                                    .center
                                    .map(|c| origin_of(c, "a radial center"))
                                    .transpose()?;
                                radial.radius = clamp(radial.radius, 0.0..=4.0, "a radial radius")?;
                                UiGradientShape::Radial(radial)
                            }
                        })
                    })
                    .transpose()?;
                UiFill::Gradient(gradient)
            }
            UiFill::Image(mut image) => {
                self.aero = true;
                images.push(image.image_key.clone());
                image.opacity = within(image.opacity, 0.0..=1.0, "an image's opacity")?;
                UiFill::Image(image)
            }
            UiFill::Shader(mut shader) => {
                self.aero = true;
                if shader.key.len() != crate::limits::SHADER_KEY_BYTES {
                    return Err(InvalidUi::ShaderKeyLength(shader.key.len()));
                }
                if shader.params.len() > crate::limits::MAX_UI_FILL_PARAMS {
                    return Err(InvalidUi::ShaderParams(shader.params.len()));
                }
                for param in &mut shader.params {
                    *param = finite(*param, "a shader fill's param")?;
                }
                UiFill::Shader(shader)
            }
        })
    }
}

const OFFSET: RangeInclusive<f32> = -256.0..=256.0;
const SCALE: RangeInclusive<f32> = 0.0..=4.0;
const ROTATION: RangeInclusive<f32> = -3600.0..=3600.0;
const PX: RangeInclusive<f32> = 0.0..=4096.0;

fn finite(value: f32, what: &'static str) -> Result<f32, InvalidUi> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(InvalidUi::NotFinite(what))
    }
}

fn clamp(value: f32, range: RangeInclusive<f32>, what: &'static str) -> Result<f32, InvalidUi> {
    Ok(finite(value, what)?.clamp(*range.start(), *range.end()))
}

fn within(
    value: Option<f32>,
    range: RangeInclusive<f32>,
    what: &'static str,
) -> Result<Option<f32>, InvalidUi> {
    value.map(|v| clamp(v, range, what)).transpose()
}

fn px(value: Option<f32>, what: &'static str) -> Result<Option<f32>, InvalidUi> {
    within(value, PX, what)
}

fn edges_of(
    UiEdges {
        top,
        right,
        bottom,
        left,
    }: UiEdges,
    what: &'static str,
) -> Result<UiEdges, InvalidUi> {
    Ok(UiEdges {
        top: clamp(top, PX, what)?,
        right: clamp(right, PX, what)?,
        bottom: clamp(bottom, PX, what)?,
        left: clamp(left, PX, what)?,
    })
}

fn length(value: Option<UiLength>, what: &'static str) -> Result<Option<UiLength>, InvalidUi> {
    value
        .map(|length| {
            Ok(match length {
                UiLength::Auto => UiLength::Auto,
                UiLength::Px(px) => UiLength::Px(clamp(px, PX, what)?),
                UiLength::Fraction(f) => UiLength::Fraction(clamp(f, 0.0..=1.0, what)?),
            })
        })
        .transpose()
}

fn vec2(v: UiVec2, range: RangeInclusive<f32>, what: &'static str) -> Result<UiVec2, InvalidUi> {
    Ok(UiVec2 {
        x: clamp(v.x, range.clone(), what)?,
        y: clamp(v.y, range, what)?,
    })
}

fn origin_of(o: UiOrigin, what: &'static str) -> Result<UiOrigin, InvalidUi> {
    Ok(UiOrigin {
        x: clamp(o.x, 0.0..=1.0, what)?,
        y: clamp(o.y, 0.0..=1.0, what)?,
    })
}

fn backdrop_of(backdrop: UiBackdrop) -> Result<UiBackdrop, InvalidUi> {
    Ok(UiBackdrop {
        blur_radius: clamp(backdrop.blur_radius, 0.0..=64.0, "blur_radius")?,
        saturation: within(backdrop.saturation, 0.0..=2.0, "saturation")?,
        ..backdrop
    })
}

fn shadow_of(shadow: UiShadow) -> Result<UiShadow, InvalidUi> {
    Ok(UiShadow {
        radius: clamp(shadow.radius, 0.0..=256.0, "a shadow's radius")?,
        offset_x: clamp(shadow.offset_x, OFFSET, "a shadow's offset")?,
        offset_y: clamp(shadow.offset_y, OFFSET, "a shadow's offset")?,
        spread: clamp(shadow.spread, 0.0..=256.0, "a shadow's spread")?,
        ..shadow
    })
}

fn text_shadow_of(shadow: UiTextShadow) -> Result<UiTextShadow, InvalidUi> {
    let offset = -MAX_TEXT_SHADOW_OFFSET..=MAX_TEXT_SHADOW_OFFSET;
    Ok(UiTextShadow {
        radius: clamp(
            shadow.radius,
            0.0..=MAX_TEXT_SHADOW_RADIUS,
            "a text shadow's radius",
        )?,
        offset_x: clamp(shadow.offset_x, offset.clone(), "a text shadow's offset")?,
        offset_y: clamp(shadow.offset_y, offset, "a text shadow's offset")?,
        spread: clamp(
            shadow.spread,
            0.0..=MAX_TEXT_SHADOW_SPREAD,
            "a text shadow's spread",
        )?,
        ..shadow
    })
}

/// The property a motion value moves.
fn property_of(value: &UiMotionValue) -> u8 {
    match value {
        UiMotionValue::Offset(_) => 0,
        UiMotionValue::Scale(_) => 1,
        UiMotionValue::Rotation(_) => 2,
        UiMotionValue::Opacity(_) => 3,
        UiMotionValue::Tint(_) => 4,
    }
}

fn motion_value(value: UiMotionValue) -> Result<UiMotionValue, InvalidUi> {
    Ok(match value {
        UiMotionValue::Offset(v) => UiMotionValue::Offset(vec2(v, OFFSET, "a track's offset")?),
        UiMotionValue::Scale(v) => UiMotionValue::Scale(vec2(v, SCALE, "a track's scale")?),
        UiMotionValue::Rotation(r) => {
            UiMotionValue::Rotation(clamp(r, ROTATION, "a track's rotation")?)
        }
        UiMotionValue::Opacity(o) => {
            UiMotionValue::Opacity(clamp(o, 0.0..=1.0, "a track's opacity")?)
        }
        UiMotionValue::Tint(tint) => UiMotionValue::Tint(tint),
    })
}

fn curve_of(curve: Option<Curve>) -> Result<Option<Curve>, InvalidUi> {
    curve
        .map(|c| transition::checked_curve(c).map_err(|why| InvalidUi::BadCurve(why.to_string())))
        .transpose()
}

/// `track` checked and clamped, and the property it moves.
fn track_of(track: UiTrack) -> Result<(UiTrack, u8), InvalidUi> {
    let UiTrack {
        trigger,
        segments,
        repeat,
    } = track;
    if !SEGMENTS.contains(&segments.len()) {
        return Err(InvalidUi::Segments(segments.len()));
    }
    let property = property_of(&segments[0].value);
    if segments.iter().any(|s| property_of(&s.value) != property) {
        return Err(InvalidUi::MixedTrack);
    }
    let repeat = match repeat {
        Some(0) => return Err(InvalidUi::EndlessLoop),
        repeat => repeat.map(|r| r.min(MAX_REPEAT)),
    };
    let segments = segments
        .into_iter()
        .map(|segment| {
            Ok(crate::contract::ui::UiSegment {
                delay_ms: segment.delay_ms.min(MAX_SEGMENT_MS),
                duration_ms: segment.duration_ms.min(MAX_SEGMENT_MS),
                value: motion_value(segment.value)?,
                curve: curve_of(segment.curve)?,
            })
        })
        .collect::<Result<Vec<_>, InvalidUi>>()?;
    let once: u64 = segments
        .iter()
        .map(|s| u64::from(s.delay_ms) + u64::from(s.duration_ms))
        .sum();
    let total = once * u64::from(repeat.unwrap_or(1));
    if total > MAX_TRACK_MS {
        return Err(InvalidUi::TrackTooLong(total));
    }
    Ok((
        UiTrack {
            trigger,
            segments,
            repeat,
        },
        property,
    ))
}

pub(crate) fn animation_of(animation: UiAnimation) -> Result<UiAnimation, InvalidUi> {
    Ok(match animation {
        UiAnimation::None => UiAnimation::None,
        UiAnimation::Spring(mut spring) => {
            spring.response = clamp(spring.response, 0.05..=5.0, "a spring's response")?;
            spring.damping_fraction = clamp(
                spring.damping_fraction,
                0.1..=2.0,
                "a spring's damping fraction",
            )?;
            UiAnimation::Spring(spring)
        }
        UiAnimation::Timed(spec) => UiAnimation::Timed(AnimationSpec {
            duration_ms: spec.duration_ms.min(MAX_DURATION_MS),
            curve: curve_of(spec.curve)?,
            ..spec
        }),
    })
}

fn animations_of(
    animations: Vec<UiPropertyAnimation>,
) -> Result<Vec<UiPropertyAnimation>, InvalidUi> {
    let mut seen = HashSet::new();
    animations
        .into_iter()
        .map(
            |UiPropertyAnimation {
                 property,
                 animation,
             }| {
                if !seen.insert(property) {
                    return Err(InvalidUi::AnimationTwice(property));
                }
                Ok(UiPropertyAnimation {
                    property,
                    animation: animation_of(animation)?,
                })
            },
        )
        .collect()
}

pub(crate) fn stage_of(stage: &UiStage) -> Result<(), InvalidUi> {
    match *stage {
        UiStage::Map(map) => {
            for v in [map.in0, map.in1, map.out0, map.out1] {
                finite(v, "a map")?;
            }
            if map.in0 == map.in1 {
                return Err(InvalidUi::MapOfNothing);
            }
        }
        UiStage::Clamp(c) => {
            finite(c.min, "a clamp")?;
            finite(c.max, "a clamp")?;
            if c.min > c.max {
                return Err(InvalidUi::ClampOutOfOrder);
            }
        }
        UiStage::Rubber(r) => {
            for v in [r.min, r.max, r.range] {
                finite(v, "a rubber band")?;
            }
            if r.min > r.max || r.range <= 0.0 {
                return Err(InvalidUi::BadRubber);
            }
        }
    }
    Ok(())
}
