// SPDX-License-Identifier: GPL-3.0-or-later
//! The UI the policy declared, as kokeWM takes it (version 3; m6-plan 3.46, 4.3, 4.3a, 4.11;
//! m6-stage3-freeze 1, 4): a batch's UI commands ([`UiChange`]) are checked together after
//! the batch, in their order, against the declarations before it ([`UiDeclarations::apply`]).
//!
//! | What | Refused (`DeclarationsRefused`, kind UI) when | Else |
//! |---|---|---|
//! | `UiDeclare` | `revision` 0; past a cap of [`limits`] or against a rule of [`check`]'s table (INVALID); an image not held (UNKNOWN_IMAGE); a second slot of the default package; a 65th slot | the slot is replaced in its place (or added last, or forgotten), without its windows' diffs |
//! | a slot's `UiPatch` | the slot is not declared, or declared with another `revision` (STALE); an operation against [`patch`]'s table (a tree on the way past a cap, or what the operation brings against [`check`]'s rows, among them), or the tree after the last that [`check`] refuses (INVALID); an image not held (UNKNOWN_IMAGE) | applied whole; its windows' diffs are applied again to the new tree (one that no longer applies is dropped) |
//! | a window's `UiPatch` (`window`) | as a slot's, and `SetInsets` (INVALID) | dropped, not refused: a slot not declared or of another `revision`, a window not in the world, an answer to a notice before the last one answered ([`ToldNotices`]). Else it replaces the window's diff whole (no operations: no diff) |
//! | the batch | the declarations after it pass kokeWM's whole budget ([`limits::BUDGET`]): every UI command of the batch (BUDGET); a `ResetDeclarations` of the batch still stands | |
//!
//! A refused command changes nothing; the batch's other commands stand. A window's patch with
//! a `rebuild_id` whose `revision` is the slot's answers the notice ([`RebuildAnswer`]),
//! applied, refused or dropped for a later one's.

pub mod check;
pub mod limits;
pub mod patch;

mod declared;

pub use declared::{
    DroppedPatch, DroppedWhy, PatchedWindow, RebuildAnswer, UiApplied, UiDeclarations,
};

use crate::contract::ui::{UiBindTarget, UiNodeId, UiProperty};
use crate::contract::{
    DeclarationKind, DeclarationRefusal, DeclareImage, PolicyWindowId, RefusedDeclaration,
    UiDeclare, UiPatch, UiSlotId,
};

/// What kokeWM holds of the images the declarations name: an image it does not hold refuses
/// the declaration ([`DeclarationRefusal::UnknownImage`]).
pub trait KnownImages {
    /// Whether kokeWM holds the image of `key`.
    fn knows(&self, key: &[u8]) -> bool;
}

impl<F: Fn(&[u8]) -> bool> KnownImages for F {
    fn knows(&self, key: &[u8]) -> bool {
        self(key)
    }
}

/// The rebuild notices kokeWM told of its windows, in the order it told them: a window keeps the
/// tree of the latest one answered, whatever the order the answers come in.
pub trait ToldNotices {
    /// Where notice `rebuild_id` of `window` and `slot` is in the order, a later one's place the
    /// greater; `None`: kokeWM told no such notice, or knows of it no more.
    fn place_of(&self, slot: UiSlotId, window: PolicyWindowId, rebuild_id: u32) -> Option<u64>;

    /// The place of the last notice of `window` and `slot` whose answer was applied, if one's
    /// was.
    fn answered(&self, slot: UiSlotId, window: PolicyWindowId) -> Option<u64>;
}

/// kokeWM told none.
impl ToldNotices for () {
    fn place_of(&self, _: UiSlotId, _: PolicyWindowId, _: u32) -> Option<u64> {
        None
    }

    fn answered(&self, _: UiSlotId, _: PolicyWindowId) -> Option<u64> {
        None
    }
}

/// One UI command of a batch, by its place in the batch, or the batch's
/// `ResetDeclarations` (which forgets every slot for the commands after it).
#[derive(Clone, Debug, PartialEq)]
pub enum UiChange {
    /// `ResetDeclarations`.
    Reset,
    /// `UiDeclare`.
    Declare {
        /// Its place in the batch.
        index: u32,
        /// The command's declaration.
        declare: Box<UiDeclare>,
    },
    /// `UiPatch`.
    Patch {
        /// Its place in the batch.
        index: u32,
        /// The command's patch.
        patch: UiPatch,
    },
}

/// Why kokeWM refused a UI command.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum UiRefusal {
    /// Past a cap, or against the UI's rules.
    #[error(transparent)]
    Invalid(#[from] InvalidUi),
    /// The declarations would be past kokeWM's whole budget of this.
    #[error("past the whole budget of {0}")]
    Budget(&'static str),
    /// It names an image kokeWM does not hold (this key).
    #[error("an image kokeWM does not hold")]
    UnknownImage(Vec<u8>),
    /// A slot's patch for another declaration of the slot than its current one, or for a
    /// slot not declared.
    #[error("a patch of slot {0:?} for another declaration than its current one")]
    Stale(UiSlotId),
}

impl UiRefusal {
    /// The refusal as kokeWM tells the policy of it, for the command at `index` of its batch
    /// on `slot`.
    pub fn told(&self, index: u32, slot: UiSlotId) -> RefusedDeclaration {
        let (reason, image) = match self {
            Self::Invalid(_) => (DeclarationRefusal::Invalid, Vec::new()),
            Self::Budget(_) => (DeclarationRefusal::Budget, Vec::new()),
            Self::UnknownImage(key) => (DeclarationRefusal::UnknownImage, key.clone()),
            Self::Stale(_) => (DeclarationRefusal::Stale, Vec::new()),
        };
        RefusedDeclaration {
            kind: DeclarationKind::Ui,
            index,
            detail: self.to_string(),
            reason: Some(reason),
            image,
            slot: Some(slot),
            declared_id: None,
            shader: Vec::new(),
        }
    }
}

/// What makes a declaration or a patch invalid (m6-plan 4.3, 4.3a).
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum InvalidUi {
    /// A number is NaN or infinite.
    #[error("{0} is not finite")]
    NotFinite(&'static str),
    /// A shader fill's key is not of [`crate::limits::SHADER_KEY_BYTES`]. Version 4.
    #[error("a shader fill's key of {0} bytes, not {max}", max = crate::limits::SHADER_KEY_BYTES)]
    ShaderKeyLength(usize),
    /// A shader fill of more params than [`crate::limits::MAX_UI_FILL_PARAMS`]. Version 4.
    #[error("a shader fill of {0} params, past {max}", max = crate::limits::MAX_UI_FILL_PARAMS)]
    ShaderParams(usize),
    /// A declaration's revision is 0.
    #[error("a declaration of revision 0")]
    ZeroRevision,
    /// More slots than [`limits::MAX_SLOTS`].
    #[error("past the {max} slots", max = limits::MAX_SLOTS)]
    TooManySlots,
    /// A second slot of the default package.
    #[error("a second slot of the default package")]
    TwoDefaultPackages,
    /// More nodes than [`limits::MAX_NODES`].
    #[error("{0} nodes, over {max}", max = limits::MAX_NODES)]
    TooManyNodes(usize),
    /// Deeper than [`limits::MAX_DEPTH`].
    #[error("deeper than {max}", max = limits::MAX_DEPTH)]
    TooDeep,
    /// A node of id 0.
    #[error("a node of id 0")]
    ZeroId,
    /// Two nodes of one id.
    #[error("two nodes of id {0:?}")]
    DuplicateId(UiNodeId),
    /// Children of a node that is no box.
    #[error("node {0:?} has children and is no box")]
    ChildrenOfLeaf(UiNodeId),
    /// Not exactly one client area.
    #[error("{0} client areas, not one")]
    ClientAreas(usize),
    /// A decoration cursor's tree holds what a cursor has not (a client area, a role, resize
    /// edges, a backdrop), or more nodes than [`limits::MAX_CURSOR_NODES`].
    #[error("a cursor's tree with {0}")]
    NoCursorTree(&'static str),
    /// An overlay's tree holds what an overlay has not (an input, a window, a backdrop), or
    /// more nodes than [`limits::MAX_OVERLAY_NODES`]. Version 8.
    #[error("an overlay's tree with {0}")]
    NoOverlayTree(&'static str),
    /// A client area, or an ancestor of it, with `present`.
    #[error("node {0:?} holds the client area and has present")]
    PresentOverClientArea(UiNodeId),
    /// A literal text longer than [`limits::MAX_LITERAL`].
    #[error("a text of {0} bytes, over {max}", max = limits::MAX_LITERAL)]
    LiteralTooLong(usize),
    /// More literal text in the slot than [`limits::MAX_SLOT_TEXT`].
    #[error("{0} bytes of text in the slot, over {max}", max = limits::MAX_SLOT_TEXT)]
    SlotTextTooLong(usize),
    /// A font family name longer than [`limits::MAX_FONT_NAME`].
    #[error("a font family name of {0} bytes, over {max}", max = limits::MAX_FONT_NAME)]
    FontNameTooLong(usize),
    /// More atoms than [`limits::MAX_ATOMS`].
    #[error("{0} atoms, over {max}", max = limits::MAX_ATOMS)]
    TooManyAtoms(usize),
    /// More rebuild atoms than [`limits::MAX_REBUILD_ATOMS`].
    #[error("{0} rebuild atoms, over {max}", max = limits::MAX_REBUILD_ATOMS)]
    TooManyRebuildAtoms(usize),
    /// One atom twice (in the space, or in it and the rebuild atoms).
    #[error("an atom twice")]
    DuplicateAtom,
    /// The captured state among the rebuild atoms: kokeWM never tells the host which window
    /// is shared. Version 5.
    #[error("the captured state is never a rebuild input")]
    CapturedRebuilt,
    /// A matcher's pattern longer than [`limits::MAX_PATTERN`].
    #[error("a pattern of {0} bytes, over {max}", max = limits::MAX_PATTERN)]
    PatternTooLong(usize),
    /// A mask not of [`UiMask::BYTES`](crate::contract::ui::UiMask::BYTES) bytes.
    #[error("a mask of {0} bytes, not 32")]
    MaskLength(usize),
    /// A mask holds a combination past the space's.
    #[error("a mask holds a combination past the space's {0}")]
    MaskPastSpace(usize),
    /// More cases than [`limits::MAX_CASES`].
    #[error("{0} cases, over {max}", max = limits::MAX_CASES)]
    TooManyCases(usize),
    /// More insets cases than [`limits::MAX_INSETS_CASES`].
    #[error("{0} insets cases, over {max}", max = limits::MAX_INSETS_CASES)]
    TooManyInsetsCases(usize),
    /// An insets case whose mask depends on an atom that is no window state.
    #[error("an insets case depends on an atom that is no window state")]
    InsetsOnOtherAtoms,
    /// More tracks of one node than [`limits::MAX_TRACKS`].
    #[error("{0} tracks, over {max}", max = limits::MAX_TRACKS)]
    TooManyTracks(usize),
    /// More tracks of the slot than [`limits::MAX_SLOT_TRACKS`].
    #[error("{0} tracks in the slot, over {max}", max = limits::MAX_SLOT_TRACKS)]
    SlotTracks(usize),
    /// A track's segments not in [`limits::SEGMENTS`].
    #[error("a track of {0} segments")]
    Segments(usize),
    /// A track whose segments move more than one property.
    #[error("a track moves more than one property")]
    MixedTrack,
    /// A track of `repeat` 0, an endless loop.
    #[error("a track of repeat 0 (an endless loop)")]
    EndlessLoop,
    /// A track longer than [`limits::MAX_TRACK_MS`].
    #[error("a track of {0} ms, over {max}", max = limits::MAX_TRACK_MS)]
    TrackTooLong(u64),
    /// Two tracks of one node, with one trigger, move one property.
    #[error("two tracks of one trigger move one property")]
    SameTriggerTwice,
    /// A curve kokeWM cannot follow.
    #[error("a curve kokeWM cannot follow: {0}")]
    BadCurve(String),
    /// Two animations of one property.
    #[error("two animations of {0:?}")]
    AnimationTwice(UiProperty),
    /// More bindings of one node than [`limits::MAX_BINDINGS`].
    #[error("{0} bindings, over {max}", max = limits::MAX_BINDINGS)]
    TooManyBindings(usize),
    /// More bindings of the slot than [`limits::MAX_SLOT_BINDINGS`].
    #[error("{0} bindings in the slot, over {max}", max = limits::MAX_SLOT_BINDINGS)]
    SlotBindings(usize),
    /// More stages than [`limits::MAX_STAGES`].
    #[error("{0} stages, over {max}", max = limits::MAX_STAGES)]
    TooManyStages(usize),
    /// A map from an empty range (`in0 == in1`).
    #[error("a map of in0 == in1")]
    MapOfNothing,
    /// A clamp of `min > max`.
    #[error("a clamp of min > max")]
    ClampOutOfOrder,
    /// A rubber band of `min > max` or `range <= 0`.
    #[error("a rubber band of min > max or range <= 0")]
    BadRubber,
    /// Two bindings of one node drive one target.
    #[error("two bindings drive {0:?}")]
    TargetTwice(UiBindTarget),
    /// A gradient's stops not in [`limits::STOPS`].
    #[error("a gradient of {0} stops")]
    Stops(usize),
    /// A gradient's stops not in ascending order.
    #[error("a gradient's stops are not ascending")]
    StopsOutOfOrder,
    /// More shadows than [`limits::MAX_SHADOWS`].
    #[error("{0} shadows, over {max}", max = limits::MAX_SHADOWS)]
    TooManyShadows(usize),
    /// More text shadows than [`limits::MAX_TEXT_SHADOWS`]. Version 5.
    #[error("{0} text shadows, over {max}", max = limits::MAX_TEXT_SHADOWS)]
    TooManyTextShadows(usize),
    /// A binding of the angle against its rules (m8-stage5-freeze 1.4). Version 5.
    #[error("an angle {0}")]
    Angle(&'static str),
    /// A live cursor's tree against its rules (m8-stage5-freeze 1.4). Version 5.
    #[error("a live cursor's tree with {0}")]
    LiveCursor(&'static str),
    /// A binding's chase, spin back or milliseconds per degree against their rules (an ANGLE
    /// binding's alone, a spin back a PRESS one's alone; m8-stage5-freeze 1.5). Version 5.
    #[error("a binding with {0}")]
    Turning(&'static str),
    /// More nodes with a backdrop than [`limits::MAX_BACKDROP_NODES`].
    #[error("{0} nodes with a backdrop, over {max}", max = limits::MAX_BACKDROP_NODES)]
    BackdropNodes(usize),
    /// More operations than [`limits::MAX_OPS`].
    #[error("{0} operations, over {max}", max = limits::MAX_OPS)]
    TooManyOps(usize),
    /// A patch removes the root.
    #[error("a patch removes the root")]
    RootRemoved,
    /// A window's patch sets the insets.
    #[error("a window's patch sets the insets")]
    InsetsOfWindow,
    /// An `UpdateNode` with children.
    #[error("an update of a node with children")]
    UpdateWithChildren,
    /// A `SetText` of a node that is no text.
    #[error("a text set on node {0:?}, which is no text")]
    TextOfAnotherNode(UiNodeId),
}

/// Why kokeWM refused a [`DeclareImage`].
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum InvalidImage {
    /// Its key is not of [`limits::IMAGE_KEY_BYTES`].
    #[error("a key of {0} bytes, not {max}", max = limits::IMAGE_KEY_BYTES)]
    KeyLength(usize),
    /// A side of 0 or over [`limits::MAX_IMAGE_SIDE`].
    #[error("an image of {0} by {1}")]
    Size(u32, u32),
    /// A scale outside [`limits::IMAGE_SCALE120`].
    #[error("a scale of {0}/120")]
    Scale(u32),
    /// Its pixels are not `width * height * 4` bytes.
    #[error("{have} bytes of pixels, not {want}")]
    Pixels {
        /// What it has.
        have: usize,
        /// What its size needs.
        want: usize,
    },
}

impl InvalidImage {
    /// The refusal as kokeWM tells the policy of it.
    pub fn told(&self) -> RefusedDeclaration {
        RefusedDeclaration {
            kind: DeclarationKind::Image,
            index: 0,
            detail: self.to_string(),
            reason: Some(DeclarationRefusal::Invalid),
            image: Vec::new(),
            slot: None,
            declared_id: None,
            shader: Vec::new(),
        }
    }
}

/// Checks the shape of `image` (its key's hash is the app's to check, m6-stage3-freeze 1.3).
pub fn check_image(image: &DeclareImage) -> Result<(), InvalidImage> {
    if image.key.len() != limits::IMAGE_KEY_BYTES {
        return Err(InvalidImage::KeyLength(image.key.len()));
    }
    let sides = 1..=limits::MAX_IMAGE_SIDE;
    if !sides.contains(&image.width) || !sides.contains(&image.height) {
        return Err(InvalidImage::Size(image.width, image.height));
    }
    if !limits::IMAGE_SCALE120.contains(&image.scale120) {
        return Err(InvalidImage::Scale(image.scale120));
    }
    let want = image.width as usize * image.height as usize * 4;
    if image.rgba.len() != want {
        return Err(InvalidImage::Pixels {
            have: image.rgba.len(),
            want,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests;
