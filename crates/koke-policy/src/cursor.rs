// SPDX-License-Identifier: GPL-3.0-or-later
//! The decoration cursors the policy declared, as kokeWM takes them (version 3; m6-plan 4.8,
//! 12.27; m6-stage3-freeze 1.4): a batch's `DeclareCursor` commands ([`CursorChange`]) are
//! checked together after the batch, in their order, against the cursors before it
//! ([`CursorDeclarations::apply`]), once the batch's images are in (m6-plan 3.46).
//!
//! | What | Refused (`DeclarationsRefused`, kind CURSOR) when | Changed |
//! |---|---|---|
//! | the cursors | a cursor of an id kokeWM does not hold past [`MAX_CURSORS`] (INVALID) | |
//! | the look | an image key of another length than 32 bytes (INVALID), or one kokeWM does not hold (UNKNOWN_IMAGE); a tree against [`ui::check::cursor_tree`] (INVALID), or one naming an image kokeWM does not hold (UNKNOWN_IMAGE); from version 4, a tree that shows a window's title or app id (INVALID) | the tree's numbers as a decoration's |
//! | the hotspot | NaN or infinite (INVALID) | clamped to ±[`MAX_HOTSPOT`] |
//! | the scope | windows of an app id over [`MAX_NAME`] bytes (INVALID) | |
//! | the brightness | NaN or infinite (INVALID); from version 4, below 0 (INVALID) | clamped to 0..=[`MAX_BRIGHTNESS`] (0 is 1.0) |
//! | live (version 5) | with an image look; a button past [`LIVE_BUTTONS`]; a tree against a live cursor's rules ([`ui::check::cursor_tree`]) (each INVALID) | |
//!
//! Version 4's two stricter reads (J-4630 (1)(2); m7-plan 5) apply to its sessions only: a
//! cursor has no window, and a negative brightness read as 1.0 lights what was meant dimmed. A
//! version-3 session keeps the frozen reading.
//!
//! A refused cursor changes nothing; a `DeclareCursor` without a look forgets its cursor, and
//! `ResetDeclarations` forgets them all (the plain cursor). Which cursor shows where (a node's
//! hover over a window's over everywhere), and how, is the app's.

use crate::check::MAX_NAME;
use crate::contract::ui::{UiContent, UiNode, UiText};
use crate::contract::{
    CursorDecl, CursorId, CursorLook, CursorScope, DeclarationKind, DeclarationRefusal,
    DeclareCursor, Point, RefusedDeclaration,
};
use crate::ui::{self, InvalidUi, KnownImages};

/// The most cursors the policy may declare.
pub const MAX_CURSORS: usize = 64;

/// The highest factor on a cursor's colors on an HDR output.
pub const MAX_BRIGHTNESS: f64 = 8.0;

/// The farthest a hotspot is from the look's origin, in logical pixels.
pub const MAX_HOTSPOT: f64 = 256.0;

/// The buttons a live cursor may name (version 5; m8-stage5-freeze 1.6): bits 0 `BTN_LEFT`, 1
/// `BTN_RIGHT`, 2 `BTN_MIDDLE`, 3 `BTN_SIDE`, 4 `BTN_EXTRA`.
pub const LIVE_BUTTONS: u32 = 0b1_1111;

/// The length of an image's key (SHA-256).
const KEY_BYTES: usize = 32;

/// The first version of the contract whose sessions have the stricter reads.
const STRICTER_FROM: u32 = 4;

/// One cursor command of a batch, by its place in the batch, or the batch's
/// `ResetDeclarations` (which forgets every cursor for the commands after it).
#[derive(Clone, Debug, PartialEq)]
pub enum CursorChange {
    /// `ResetDeclarations`.
    Reset,
    /// `DeclareCursor`.
    Declare {
        /// Its place in the batch.
        index: u32,
        /// The command's declaration.
        declare: Box<DeclareCursor>,
        /// The version of the session that sent it.
        version: u32,
    },
}

/// Why kokeWM refused a cursor.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum CursorRefusal {
    /// Past [`MAX_CURSORS`].
    #[error("past the {MAX_CURSORS} cursors")]
    TooManyCursors,
    /// A number is NaN or infinite.
    #[error("its {0} is not finite")]
    NotFinite(&'static str),
    /// A negative brightness, from version 4.
    #[error("a negative brightness")]
    NegativeBrightness,
    /// A tree that shows a window's title or app id, from version 4.
    #[error("a window's title or app id in its tree (a cursor has no window)")]
    WindowText,
    /// An image's key of another length than SHA-256's.
    #[error("an image key of {0} bytes")]
    KeyLength(usize),
    /// Windows of an app id too long.
    #[error("an app id over {MAX_NAME} bytes")]
    AppIdTooLong,
    /// A tree kokeWM does not take as a cursor's.
    #[error(transparent)]
    Tree(#[from] InvalidUi),
    /// It names an image kokeWM does not hold (this key).
    #[error("an image kokeWM does not hold")]
    UnknownImage(Vec<u8>),
    /// A live cursor of an image look, version 5.
    #[error("a live cursor of an image look")]
    LiveImage,
    /// A live cursor's buttons past [`LIVE_BUTTONS`], version 5.
    #[error("a live cursor's buttons {0:#x}, past bits 0 to 4")]
    LiveButtons(u32),
}

impl CursorRefusal {
    /// The refusal as kokeWM tells the policy of it, for the command at `index` of its batch.
    pub fn told(&self, index: u32) -> RefusedDeclaration {
        let (reason, image) = match self {
            Self::UnknownImage(key) => (DeclarationRefusal::UnknownImage, key.clone()),
            _ => (DeclarationRefusal::Invalid, Vec::new()),
        };
        RefusedDeclaration {
            kind: DeclarationKind::Cursor,
            index,
            detail: self.to_string(),
            reason: Some(reason),
            image,
            slot: None,
            declared_id: None,
            shader: Vec::new(),
        }
    }
}

/// The cursors the policy declared, in the order it first declared each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CursorDeclarations {
    cursors: Vec<(CursorId, CursorDecl)>,
}

/// What a batch made of the cursors.
#[derive(Clone, Debug, PartialEq)]
pub struct CursorApplied {
    /// The cursors after the batch.
    pub declarations: CursorDeclarations,
    /// What kokeWM refused, by the commands' places in the batch.
    pub refused: Vec<RefusedDeclaration>,
}

impl CursorDeclarations {
    /// The cursors, each checked, in the order they were first declared.
    pub fn cursors(&self) -> impl Iterator<Item = (CursorId, &CursorDecl)> {
        self.cursors.iter().map(|(id, cursor)| (*id, cursor))
    }

    /// The cursor of `id`, if the policy declared it.
    pub fn get(&self, id: CursorId) -> Option<&CursorDecl> {
        self.cursors().find(|(i, _)| *i == id).map(|(_, c)| c)
    }

    /// Whether the policy declared no cursor (the plain cursor everywhere).
    pub fn is_empty(&self) -> bool {
        self.cursors.is_empty()
    }

    /// What `changes`, a batch's cursor commands in its order, make of these cursors, with the
    /// images `images` holds.
    pub fn apply(&self, changes: &[CursorChange], images: &impl KnownImages) -> CursorApplied {
        let mut next = self.clone();
        let mut refused = Vec::new();
        for change in changes {
            match change {
                CursorChange::Reset => next.cursors.clear(),
                CursorChange::Declare {
                    index,
                    declare,
                    version,
                } => {
                    let stricter = *version >= STRICTER_FROM;
                    if let Err(why) = next.declare(DeclareCursor::clone(declare), images, stricter)
                    {
                        refused.push(why.told(*index));
                    }
                }
            }
        }
        CursorApplied {
            declarations: next,
            refused,
        }
    }

    fn declare(
        &mut self,
        DeclareCursor { id, cursor }: DeclareCursor,
        images: &impl KnownImages,
        stricter: bool,
    ) -> Result<(), CursorRefusal> {
        let at = self.cursors.iter().position(|(i, _)| *i == id);
        let Some(cursor) = cursor else {
            if let Some(at) = at {
                self.cursors.remove(at);
            }
            return Ok(());
        };
        let cursor = checked(cursor, images, stricter)?;
        match at {
            Some(at) => self.cursors[at].1 = cursor,
            None if self.cursors.len() >= MAX_CURSORS => return Err(CursorRefusal::TooManyCursors),
            None => self.cursors.push((id, cursor)),
        }
        Ok(())
    }
}

/// `cursor` checked and clamped, against the images `images` holds; `stricter`: as a version-4
/// session's.
fn checked(
    cursor: CursorDecl,
    images: &impl KnownImages,
    stricter: bool,
) -> Result<CursorDecl, CursorRefusal> {
    let CursorDecl {
        look,
        hotspot,
        scope,
        form,
        brightness,
        live,
    } = cursor;
    if let Some(live) = live {
        if matches!(look, CursorLook::Image(_)) {
            return Err(CursorRefusal::LiveImage);
        }
        if live.buttons & !LIVE_BUTTONS != 0 {
            return Err(CursorRefusal::LiveButtons(live.buttons));
        }
    }
    let (look, named) = match look {
        CursorLook::Image(key) => (CursorLook::Image(key.clone()), vec![key]),
        CursorLook::Tree(root) => {
            let (root, named) = ui::check::cursor_tree(*root, live.is_some())?;
            if stricter && shows_window_text(&root) {
                return Err(CursorRefusal::WindowText);
            }
            (CursorLook::Tree(Box::new(root)), named)
        }
    };
    // Every key's length before any is looked up (CP-M6-4 H4-2): a tree's keys too.
    if let Some(key) = named.iter().find(|key| key.len() != KEY_BYTES) {
        return Err(CursorRefusal::KeyLength(key.len()));
    }
    if let Some(key) = named.into_iter().find(|key| !images.knows(key)) {
        return Err(CursorRefusal::UnknownImage(key));
    }
    let hotspot = Point {
        x: within(hotspot.x, MAX_HOTSPOT, "hotspot")?,
        y: within(hotspot.y, MAX_HOTSPOT, "hotspot")?,
    };
    if let CursorScope::Windows(windows) = &scope
        && windows.app_id.len() > MAX_NAME
    {
        return Err(CursorRefusal::AppIdTooLong);
    }
    if !brightness.is_finite() {
        return Err(CursorRefusal::NotFinite("brightness"));
    }
    if stricter && brightness < 0.0 {
        return Err(CursorRefusal::NegativeBrightness);
    }
    Ok(CursorDecl {
        look,
        hotspot,
        scope,
        form,
        brightness: brightness.clamp(0.0, MAX_BRIGHTNESS),
        live,
    })
}

/// Whether a checked tree (at most [`ui::limits::MAX_CURSOR_NODES`] nodes) shows a window's text.
fn shows_window_text(node: &UiNode) -> bool {
    matches!(
        node.content,
        UiContent::Text(UiText::WindowTitle | UiText::WindowAppId)
    ) || node.children.iter().any(shows_window_text)
}

/// `value` clamped to ±`max`; NaN and infinities refused.
fn within(value: f64, max: f64, what: &'static str) -> Result<f64, CursorRefusal> {
    if value.is_finite() {
        Ok(value.clamp(-max, max))
    } else {
        Err(CursorRefusal::NotFinite(what))
    }
}

#[cfg(test)]
mod tests;
