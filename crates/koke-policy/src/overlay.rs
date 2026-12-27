// SPDX-License-Identifier: GPL-3.0-or-later
//! The overlays the policy shows for a time, as kokeWM takes them (version 8; ADR-047): each
//! `ShowOverlay` of a batch is checked after the batch, once its images are in ([`check`]).
//!
//! | What | Refused (`DeclarationsRefused`, kind OVERLAY) when | Changed |
//! |---|---|---|
//! | the tree | against [`ui::check::overlay_tree`], or a root whose width and height are not each 1 to [`MAX_SIDE`] px (INVALID); an image key of another length than 32 bytes (INVALID), or one kokeWM does not hold (UNKNOWN_IMAGE) | its numbers as a decoration's; its size to whole px |
//! | the margin | NaN or infinite (INVALID) | clamped to ±[`MAX_MARGIN`] |
//! | the time | | 0 is [`DEFAULT_TIME`]; clamped to [`MAX_TIME`] |
//! | the overlays | one past [`MAX_OVERLAYS`] at once (BUDGET); past the first [`MAX_PER_BATCH`] commands of a batch, whatever they hold (BUDGET) | |
//!
//! Which ones show now, and where, is the app's.

use std::time::Duration;

use crate::contract::ui::{UiLength, UiNode, UiVec2};
use crate::contract::{
    DeclarationKind, DeclarationRefusal, Overlay, OverlayAnchor, OverlayId, PolicyOutputId,
    RefusedDeclaration, ShowOverlay,
};
use crate::ui::{self, InvalidUi, KnownImages};

/// The most overlays shown at once.
pub const MAX_OVERLAYS: usize = 4;

/// The most `ShowOverlay`s of one batch kokeWM reads, those that let one go too: the last one
/// of an id decides what it shows, so a batch needs few.
pub const MAX_PER_BATCH: usize = 64;

/// An overlay's largest side, in logical px.
pub const MAX_SIDE: u32 = 640;

/// The farthest an overlay is moved from its anchor, in logical px.
pub const MAX_MARGIN: f32 = 4096.0;

/// How long an overlay that does not say is shown.
pub const DEFAULT_TIME: Duration = Duration::from_millis(1500);

/// The longest an overlay is shown by one `ShowOverlay`.
pub const MAX_TIME: Duration = Duration::from_secs(10);

/// The longest an overlay shown again and again without a pause stays.
pub const MAX_RUN: Duration = Duration::from_secs(60);

/// The length of an image's key (SHA-256).
const KEY_BYTES: usize = 32;

/// One `ShowOverlay` of a batch, by its place in the batch.
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayChange {
    /// Its place.
    pub index: u32,
    /// The command.
    pub show: Box<ShowOverlay>,
}

/// An overlay kokeWM takes.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckedOverlay {
    /// What it shows, its numbers clamped.
    pub tree: UiNode,
    /// Its size, in logical px.
    pub size: (u32, u32),
    /// The output the policy named.
    pub output: Option<PolicyOutputId>,
    /// The part of the output it lies at.
    pub anchor: OverlayAnchor,
    /// How far it is moved from there, in logical px ([`Overlay::margin`]).
    pub margin: UiVec2,
    /// How long it is shown before it fades.
    pub time: Duration,
}

/// Why kokeWM refused an overlay.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum OverlayRefusal {
    /// Past [`MAX_OVERLAYS`].
    #[error("past the {MAX_OVERLAYS} overlays shown at once")]
    TooMany,
    /// Past [`MAX_PER_BATCH`]: it was not read.
    #[error("past the {MAX_PER_BATCH} overlay commands read of a batch")]
    PastBatch,
    /// A tree kokeWM does not take as an overlay's.
    #[error(transparent)]
    Tree(#[from] InvalidUi),
    /// Its root's width and height are not each 1 to [`MAX_SIDE`] px.
    #[error("a root whose width and height are not each 1 to {MAX_SIDE} px")]
    Size,
    /// A margin that is NaN or infinite.
    #[error("its margin is not finite")]
    Margin,
    /// An image's key of another length than SHA-256's.
    #[error("an image key of {0} bytes")]
    KeyLength(usize),
    /// It names an image kokeWM does not hold (this key).
    #[error("an image kokeWM does not hold")]
    UnknownImage(Vec<u8>),
    /// A tree the app cannot lay out, for this reason.
    #[error("a tree that cannot be laid out: {0}")]
    Layout(String),
}

impl OverlayRefusal {
    /// The refusal as kokeWM tells the policy of it, for the command at `index` of its batch
    /// that shows overlay `id`.
    pub fn told(&self, index: u32, id: OverlayId) -> RefusedDeclaration {
        let (reason, image) = match self {
            Self::UnknownImage(key) => (DeclarationRefusal::UnknownImage, key.clone()),
            Self::TooMany | Self::PastBatch => (DeclarationRefusal::Budget, Vec::new()),
            _ => (DeclarationRefusal::Invalid, Vec::new()),
        };
        RefusedDeclaration {
            kind: DeclarationKind::Overlay,
            index,
            detail: self.to_string(),
            reason: Some(reason),
            image,
            slot: None,
            declared_id: Some(id.0),
            shader: Vec::new(),
        }
    }
}

/// `overlay` checked and clamped, against the images `images` holds.
pub fn check(
    overlay: Overlay,
    images: &impl KnownImages,
) -> Result<CheckedOverlay, OverlayRefusal> {
    let Overlay {
        tree,
        output,
        anchor,
        margin,
        duration_ms,
    } = overlay;
    let (tree, named) = ui::check::overlay_tree(tree)?;
    let size = size_of(&tree).ok_or(OverlayRefusal::Size)?;
    if let Some(key) = named.iter().find(|key| key.len() != KEY_BYTES) {
        return Err(OverlayRefusal::KeyLength(key.len()));
    }
    if let Some(key) = named.into_iter().find(|key| !images.knows(key)) {
        return Err(OverlayRefusal::UnknownImage(key));
    }
    if !margin.x.is_finite() || !margin.y.is_finite() {
        return Err(OverlayRefusal::Margin);
    }
    Ok(CheckedOverlay {
        tree,
        size,
        output,
        anchor,
        margin: UiVec2 {
            x: margin.x.clamp(-MAX_MARGIN, MAX_MARGIN),
            y: margin.y.clamp(-MAX_MARGIN, MAX_MARGIN),
        },
        time: match duration_ms {
            0 => DEFAULT_TIME,
            ms => Duration::from_millis(ms.into()).min(MAX_TIME),
        },
    })
}

/// The size of a tree whose root says it in px within the bounds, rounded to whole px.
fn size_of(root: &UiNode) -> Option<(u32, u32)> {
    let side = |length: Option<UiLength>| match length {
        Some(UiLength::Px(px)) if (1.0..=MAX_SIDE as f32).contains(&px) => Some(px.round() as u32),
        _ => None,
    };
    let style = root.style.as_ref()?;
    Some((side(style.width)?, side(style.height)?))
}

#[cfg(test)]
mod tests;
