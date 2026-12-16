// SPDX-License-Identifier: GPL-3.0-or-later
//! The copy's file format (ADR-031 decision 42): a header, then a body of its stages, each a
//! run of the contract's stage-3 wire messages.
//!
//! | Part | Bytes |
//! |---|---|
//! | the header ([`HEADER`]) | the magic `KOKEUILG`; the format ([`FORMAT`], u32 LE); the contract's stage ([`STAGE`], u32 LE); the body's length (u64 LE); the body's SHA-256 |
//! | the body | the stages present, each its kind (1: now, 2: default), its length (u64 LE) and its frames |
//! | a stage's frames | the policy's messages as the wire frames them (`koke_policy::wire`): a `DeclareImage` for each image, then a `Commands` of one `UiDeclare` for each slot, in the slots' order, with declarations projected for older readers ([`as_copied`]) |
//!
//! Reading checks the header, the length and the digest before anything of the body: a file of
//! another format or stage, cut short, with bytes after its body or whose digest does not
//! match is not read further ([`FormatError`]). What the frames say is checked as the host's
//! declarations are, elsewhere (`super::set`).

use koke_policy::contract::ui::{
    UiAtom, UiBindTarget, UiContent, UiDecoration, UiMask, UiNode, UiProperty, UiSlotKind,
    UiStateAtom,
};
use koke_policy::contract::{Command, FromPolicy, UiDeclare};
use koke_policy::wire::{Decoder, Encoder, MAX_FRAME, WireError};
use sha2::{Digest as _, Sha256};

use super::set::{StageSet, StageSlot};

/// What a copy starts with.
const MAGIC: &[u8; 8] = b"KOKEUILG";
/// The format's version; another is not read (kokeWM was upgraded or downgraded).
pub(crate) const FORMAT: u32 = 1;
/// The stage of the policy contract whose messages the stages hold.
pub(crate) const STAGE: u32 = 3;
/// The header's length: the magic, the format, the stage, the body's length and its digest.
pub(crate) const HEADER: usize = 8 + 4 + 4 + 8 + 32;
/// A stage's kind and length.
const STAGE_HEAD: usize = 1 + 8;

/// Which stage a part of the body is.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Kind {
    Now = 1,
    Default = 2,
}

/// The stages of a copy, as their frames.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stages<'a> {
    /// The now stage.
    pub(crate) now: Option<&'a [u8]>,
    /// The default stage.
    pub(crate) default: Option<&'a [u8]>,
}

/// Why kokeWM does not read a copy, or a stage of it.
#[derive(Debug, thiserror::Error)]
pub(crate) enum FormatError {
    /// Shorter than a header, or not a copy.
    #[error("not a copy of kokeWM's UI")]
    NotACopy,
    /// Another format.
    #[error("a copy of format {0}, not {FORMAT}")]
    Format(u32),
    /// Of another stage of the contract.
    #[error("a copy of the contract's stage {0}, not {STAGE}")]
    Stage(u32),
    /// Its body is not as long as its header says.
    #[error("a body of {have} bytes, not {want}")]
    Length {
        /// What the file has.
        have: u64,
        /// What its header says.
        want: u64,
    },
    /// Its body's SHA-256 is not the header's.
    #[error("a body whose SHA-256 does not match")]
    Digest,
    /// Its body's stages are not as the format has them.
    #[error("a body of broken stages")]
    Stages,
    /// A stage's frames are not the policy's messages.
    #[error("a stage's frames: {0}")]
    Wire(#[from] WireError),
    /// A stage holds another message than an image or a slot's declaration.
    #[error("a stage holds a message it does not keep")]
    Message,
}

/// `set` as a stage's frames.
pub(crate) fn encode_stage(set: &StageSet) -> Result<Vec<u8>, WireError> {
    let encoder = Encoder::default();
    let mut out = Vec::new();
    for image in &set.images {
        out.extend(encoder.encode(FromPolicy::DeclareImage(image.clone()))?);
    }
    for slot in &set.slots {
        out.extend(
            encoder.encode(FromPolicy::Commands(vec![Command::UiDeclare(Box::new(
                as_copied(slot.declare()),
            ))]))?,
        );
    }
    Ok(out)
}

/// `declare` as the copy holds it (m8-stage5-freeze 3, J-8452): without the text shadows'
/// animation and mix, with `Captured` and `HasIcon` fixed false ([`without_atom`]), and with
/// app icon leaves written as empty boxes. Static text shadows use a field older builds skip.
/// A shader fill is the writer's to keep out (`StageSet::has_fills`).
fn as_copied(mut declare: UiDeclare) -> UiDeclare {
    fn strip(node: &mut UiNode) {
        if node.content == UiContent::WindowAppIcon {
            node.content = UiContent::Box;
        }
        node.animations
            .retain(|a| a.property != UiProperty::TextShadows);
        node.bindings
            .retain(|b| b.target != UiBindTarget::TextShadowMix);
        node.children.iter_mut().for_each(strip);
    }
    if let Some(UiSlotKind::Decoration(decoration)) = &mut declare.kind {
        strip(&mut decoration.root);
        without_atom(decoration, &UiAtom::State(UiStateAtom::Captured));
        without_atom(decoration, &UiAtom::State(UiStateAtom::HasIcon));
    }
    declare
}

/// `decoration` with `atom` fixed false: out of its rebuild inputs and space, and every mask (a
/// node's presence and cases, the insets' cases) holding combination `c` of the space left iff
/// it held the combination of the space before that is `c` with `atom` false.
pub(super) fn without_atom(decoration: &mut UiDecoration, atom: &UiAtom) {
    fn project(mask: &mut UiMask, at: usize, combinations: usize) {
        let low = (1 << at) - 1;
        *mask =
            UiMask::of((0..combinations).filter(|&c| mask.holds((c & low) | ((c & !low) << 1))));
    }
    fn masks(node: &mut UiNode, at: usize, combinations: usize) {
        if let Some(present) = &mut node.present {
            project(present, at, combinations);
        }
        for case in &mut node.cases {
            project(&mut case.when, at, combinations);
        }
        for child in &mut node.children {
            masks(child, at, combinations);
        }
    }
    if let Some(rebuild) = decoration
        .rebuild_on
        .as_mut()
        .filter(|rebuild| rebuild.atoms.contains(atom))
    {
        rebuild.atoms.retain(|input| input != atom);
        if rebuild.atoms.is_empty() && !rebuild.title && !rebuild.app_id {
            decoration.rebuild_on = None;
        }
    }
    let Some(space) = &mut decoration.space else {
        return;
    };
    let Some(at) = space.atoms.iter().position(|a| a == atom) else {
        return;
    };
    space.atoms.remove(at);
    let combinations = 1 << space.atoms.len();
    if space.atoms.is_empty() {
        decoration.space = None;
    }
    masks(&mut decoration.root, at, combinations);
    for case in &mut decoration.insets_cases {
        project(&mut case.when, at, combinations);
    }
}

/// The set of a stage's `frames`.
pub(crate) fn decode_stage(frames: &[u8]) -> Result<StageSet, FormatError> {
    let mut set = StageSet::default();
    let mut at = 0;
    while at < frames.len() {
        let (prefix, len) = length_prefix(&frames[at..]).ok_or(FormatError::Stages)?;
        let end = at
            .checked_add(prefix)
            .and_then(|start| start.checked_add(len))
            .ok_or(FormatError::Stages)?;
        let frame = frames.get(at..end).ok_or(FormatError::Stages)?;
        let mut decoder = Decoder::new(MAX_FRAME);
        decoder.push(frame);
        match decoder.next_message::<FromPolicy>()? {
            Some(FromPolicy::DeclareImage(image)) => set.images.push(image),
            Some(FromPolicy::Commands(commands)) => {
                for command in commands {
                    let Command::UiDeclare(declare) = command else {
                        return Err(FormatError::Message);
                    };
                    set.slots.push(StageSlot::from(*declare));
                }
            }
            Some(_) => return Err(FormatError::Message),
            None => return Err(FormatError::Stages),
        }
        at = end;
    }
    Ok(set)
}

/// A frame's length prefix at the start of `bytes` (a varint): its own length and the
/// body's; `None`: none there.
fn length_prefix(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut len: u64 = 0;
    for (i, &byte) in bytes.iter().take(10).enumerate() {
        len |= u64::from(byte & 0x7F) << (7 * i);
        if byte & 0x80 == 0 {
            return Some((i + 1, usize::try_from(len).ok()?));
        }
    }
    None
}

/// The bytes of a copy of `stages`' frames.
pub(crate) fn file(now: Option<&[u8]>, default: Option<&[u8]>) -> Vec<u8> {
    let mut body = Vec::new();
    for (kind, frames) in [(Kind::Now, now), (Kind::Default, default)] {
        if let Some(frames) = frames {
            body.push(kind as u8);
            body.extend((frames.len() as u64).to_le_bytes());
            body.extend_from_slice(frames);
        }
    }
    let mut out = Vec::with_capacity(HEADER + body.len());
    out.extend_from_slice(MAGIC);
    out.extend(FORMAT.to_le_bytes());
    out.extend(STAGE.to_le_bytes());
    out.extend((body.len() as u64).to_le_bytes());
    out.extend(Sha256::digest(&body));
    out.extend(body);
    out
}

/// The length of a copy of `stages`' frames.
pub(crate) fn file_len(now: Option<&[u8]>, default: Option<&[u8]>) -> u64 {
    let stage = |frames: Option<&[u8]>| frames.map_or(0, |f| (STAGE_HEAD + f.len()) as u64);
    HEADER as u64 + stage(now) + stage(default)
}

/// Whether a copy of `stages`' frames is within `cap` bytes.
pub(crate) fn fits(now: Option<&[u8]>, default: Option<&[u8]>, cap: u64) -> bool {
    file_len(now, default) <= cap
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"))
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes"))
}

/// The stages of the copy `bytes`, once its header, length and digest check.
pub(crate) fn stages(bytes: &[u8]) -> Result<Stages<'_>, FormatError> {
    if bytes.len() < HEADER || &bytes[..8] != MAGIC {
        return Err(FormatError::NotACopy);
    }
    let format = u32_at(bytes, 8);
    if format != FORMAT {
        return Err(FormatError::Format(format));
    }
    let stage = u32_at(bytes, 12);
    if stage != STAGE {
        return Err(FormatError::Stage(stage));
    }
    let want = u64_at(bytes, 16);
    let body = &bytes[HEADER..];
    if body.len() as u64 != want {
        return Err(FormatError::Length {
            have: body.len() as u64,
            want,
        });
    }
    if Sha256::digest(body).as_slice() != &bytes[24..HEADER] {
        return Err(FormatError::Digest);
    }
    let mut stages = Stages::default();
    let mut at = 0;
    while at < body.len() {
        if body.len() - at < STAGE_HEAD {
            return Err(FormatError::Stages);
        }
        let kind = body[at];
        let len = usize::try_from(u64_at(body, at + 1)).map_err(|_| FormatError::Stages)?;
        let start = at + STAGE_HEAD;
        let end = start.checked_add(len).ok_or(FormatError::Stages)?;
        let frames = body.get(start..end).ok_or(FormatError::Stages)?;
        let slot = match kind {
            k if k == Kind::Now as u8 => &mut stages.now,
            k if k == Kind::Default as u8 => &mut stages.default,
            _ => return Err(FormatError::Stages),
        };
        if slot.replace(frames).is_some() {
            return Err(FormatError::Stages);
        }
        at = end;
    }
    Ok(stages)
}
