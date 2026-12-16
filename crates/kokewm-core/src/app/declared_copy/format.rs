// SPDX-License-Identifier: GPL-3.0-or-later
//! The declared copy's file format (m7-plan 4.8): a header, then a body of its tiers, each a
//! run of the contract's wire messages of the fourth stage, or of the fifth.
//!
//! | Part | Bytes |
//! |---|---|
//! | the header ([`HEADER`]) | the magic `KOKEDCLG`; the format ([`FORMAT`], u32 LE); the contract's stage ([`STAGE_4`] or [`STAGE_5`], u32 LE: [`Tiers::stage`]); the body's length (u64 LE); the body's SHA-256 |
//! | the body | the tiers present, each its kind (1: now, 2: default), its length (u64 LE) and its frames |
//! | a tier's frames | a `Commands` of the tier's `SetAnimationRules`, then one `Commands` for each `DeclareEffect`, by id (each within the wire's frame, as the host's came), then one of a `DeclareEffect` without a body (a forget) for each effect the tier holds as a reference alone, read back as a second batch (`super::tier`; J-6112, J-6116); then, when the tier holds a simulation or a rule of one ([`encode_simulations`]; S3), one `Commands` for each `DeclareSimulation`, by id, and one of its `SetSimulationRules`; then, when it holds an overview mode ([`encode_overviews`]; O1), one `Commands` for each `DeclareOverview`, by id |
//!
//! A tier with no simulation and no simulation rule is framed byte for byte as the M7 builds
//! before the simulations framed it (96a03825), and each reads the other's. A tier with one
//! is not read by those builds: their decoder takes the unknown command for one without a
//! kind (`WireError::Missing`), so that tier is not used (they WARN once and start from the
//! other tier, else the emergency path); a later write of theirs replaces the copy with tiers
//! of no simulation (FORMAT stays 1: S3's J-6495).
//!
//! So with the overview modes (O1): a tier with no mode is framed byte for byte as before
//! (f775641a and the trees before O1's JOIN write and read it), and one with a mode is not read
//! by those builds: the builds before O1 (f775641a and earlier) take the unknown command for one
//! without a kind (`WireError::Missing`), and O1's first trees (5cdc3d5f, d9bed40f), whose
//! wire knows `DeclareOverview`, refuse it as a message a tier does not keep
//! ([`FormatError::Message`]). Either way that tier alone is not used (WARN once; the other
//! tier, else the emergency path) and a later write of theirs replaces the copy with tiers of
//! no mode (FORMAT stays 1).
//!
//! So with stage 5 (M8; m8-stage5-freeze 3, J-8418): the header names stage 5 only when a tier
//! holds a part of it (an overview mode's drop or send, `Tier::stage`); a copy without one is
//! stage 4's, byte for byte as before. M7's builds refuse a copy of stage 5 whole at its header
//! ([`FormatError::Stage`]: WARN once; the UI copy and the emergency path until the host
//! declares), and their next write replaces it with stage 4's.
//!
//! M6's copy (`<state>/ui/last-good.bin`, magic `KOKEUILG`, stage 3) is another file: neither
//! reads the other, and each refuses the other's bytes at its magic. Reading checks the
//! header, the length and the digest before anything of the body ([`FormatError`]); what the
//! frames say is checked as a host's batch is, elsewhere (`super::tier`).

use koke_policy::contract::{
    AnimationRule, Command, DeclareEffect, DeclareOverview, DeclareSimulation, FromPolicy,
    SimulationRule,
};
use koke_policy::wire::{Decoder, Encoder, MAX_FRAME, WireError};
use sha2::{Digest as _, Sha256};

use super::tier::TierKind;
use crate::app::policy::declarations::overviews::OverviewSet;
use crate::app::policy::declarations::simulations::SimulationSet;

/// What a declared copy starts with.
pub(crate) const MAGIC: &[u8; 8] = b"KOKEDCLG";
/// The format's version; another is not read.
pub(crate) const FORMAT: u32 = 1;
/// The stage of the policy contract whose messages the tiers hold when none holds a part of
/// stage 5.
pub(crate) const STAGE_4: u32 = 4;
/// The stage of a copy whose tiers hold a part of stage 5.
pub(crate) const STAGE_5: u32 = 5;
/// The header's length: the magic, the format, the stage, the body's length and its digest.
pub(crate) const HEADER: usize = 8 + 4 + 4 + 8 + 32;
/// A tier's kind and length.
const TIER_HEAD: usize = 1 + 8;

/// A tier's commands as the file holds them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TierCommands {
    /// The rules.
    pub(crate) rules: Vec<AnimationRule>,
    /// The effects, in the file's order.
    pub(crate) effects: Vec<DeclareEffect>,
    /// The simulations, in the file's order.
    pub(crate) simulations: Vec<DeclareSimulation>,
    /// Their rules (`None`: the tier holds none, as the earlier format's).
    pub(crate) simulation_rules: Option<Vec<SimulationRule>>,
    /// The overview modes, in the file's order.
    pub(crate) overviews: Vec<DeclareOverview>,
}

/// The tiers of a copy, as their frames.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tiers<'a> {
    /// The stage of the contract whose messages they hold ([`STAGE_4`] or [`STAGE_5`]).
    pub(crate) stage: u32,
    /// The now tier.
    pub(crate) now: Option<&'a [u8]>,
    /// The default tier.
    pub(crate) default: Option<&'a [u8]>,
}

/// Why kokeWM does not read a declared copy, or a tier of it.
#[derive(Debug, thiserror::Error)]
pub(crate) enum FormatError {
    /// Shorter than a header, or not a declared copy.
    #[error("not a declared copy of kokeWM's")]
    NotACopy,
    /// Another format.
    #[error("a declared copy of format {0}, not {FORMAT}")]
    Format(u32),
    /// Of another stage of the contract.
    #[error("a declared copy of the contract's stage {0}, not {STAGE_4} or {STAGE_5}")]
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
    /// Its body's tiers are not as the format has them.
    #[error("a body of broken tiers")]
    Tiers,
    /// A tier's frames are not the policy's messages.
    #[error("a tier's frames: {0}")]
    Wire(#[from] WireError),
    /// A tier holds another message than its rules, effects, simulations and overview modes.
    #[error("a tier holds a message it does not keep")]
    Message,
}

/// The frames of a tier of `rules` and `effects`.
pub(crate) fn encode_tier<'a>(
    rules: &[AnimationRule],
    effects: impl IntoIterator<Item = &'a DeclareEffect>,
) -> Result<Vec<u8>, WireError> {
    let encoder = Encoder::default();
    let mut out = encoder.encode(FromPolicy::Commands(vec![Command::SetAnimationRules(
        rules.to_vec(),
    )]))?;
    for effect in effects {
        out.extend(
            encoder.encode(FromPolicy::Commands(vec![Command::DeclareEffect(
                Box::new(effect.clone()),
            )]))?,
        );
    }
    Ok(out)
}

/// The frames of a tier's `simulations` and their rules, after its effects' (none for a set
/// that holds neither).
pub(crate) fn encode_simulations(simulations: &SimulationSet) -> Result<Vec<u8>, WireError> {
    let mut out = Vec::new();
    if simulations.is_empty() {
        return Ok(out);
    }
    let encoder = Encoder::default();
    for declare in simulations.iter() {
        out.extend(
            encoder.encode(FromPolicy::Commands(vec![Command::DeclareSimulation(
                Box::new(declare.clone()),
            )]))?,
        );
    }
    out.extend(
        encoder.encode(FromPolicy::Commands(vec![Command::SetSimulationRules(
            simulations.rules().to_vec(),
        )]))?,
    );
    Ok(out)
}

/// The frames of a tier's overview `modes`, after its simulations' (none for a set that holds
/// none).
pub(crate) fn encode_overviews(modes: &OverviewSet) -> Result<Vec<u8>, WireError> {
    let encoder = Encoder::default();
    let mut out = Vec::new();
    for declare in modes.iter() {
        out.extend(
            encoder.encode(FromPolicy::Commands(vec![Command::DeclareOverview(
                Box::new(declare.clone()),
            )]))?,
        );
    }
    Ok(out)
}

/// The commands of a tier's `frames`.
pub(crate) fn decode_tier(frames: &[u8]) -> Result<TierCommands, FormatError> {
    let mut tier = TierCommands::default();
    let mut rules = false;
    let mut at = 0;
    while at < frames.len() {
        let (prefix, len) = length_prefix(&frames[at..]).ok_or(FormatError::Tiers)?;
        let end = at
            .checked_add(prefix)
            .and_then(|start| start.checked_add(len))
            .ok_or(FormatError::Tiers)?;
        let frame = frames.get(at..end).ok_or(FormatError::Tiers)?;
        let mut decoder = Decoder::new(MAX_FRAME);
        decoder.push(frame);
        let Some(FromPolicy::Commands(commands)) = decoder.next_message::<FromPolicy>()? else {
            return Err(FormatError::Message);
        };
        for command in commands {
            match command {
                Command::SetAnimationRules(declared) if !rules => {
                    rules = true;
                    tier.rules = declared;
                }
                Command::DeclareEffect(declare) => tier.effects.push(*declare),
                Command::DeclareSimulation(declare) => tier.simulations.push(*declare),
                Command::SetSimulationRules(rules) if tier.simulation_rules.is_none() => {
                    tier.simulation_rules = Some(rules);
                }
                Command::DeclareOverview(declare) => tier.overviews.push(*declare),
                _ => return Err(FormatError::Message),
            }
        }
        at = end;
    }
    Ok(tier)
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

/// The bytes of a copy of the tiers' frames.
pub(crate) fn file(tiers: Tiers<'_>) -> Vec<u8> {
    let mut body = Vec::new();
    for (kind, frames) in [
        (TierKind::Now, tiers.now),
        (TierKind::Default, tiers.default),
    ] {
        if let Some(frames) = frames {
            body.push(kind.byte());
            body.extend((frames.len() as u64).to_le_bytes());
            body.extend_from_slice(frames);
        }
    }
    let mut out = Vec::with_capacity(HEADER + body.len());
    out.extend_from_slice(MAGIC);
    out.extend(FORMAT.to_le_bytes());
    out.extend(tiers.stage.to_le_bytes());
    out.extend((body.len() as u64).to_le_bytes());
    out.extend(Sha256::digest(&body));
    out.extend(body);
    out
}

/// The length of a copy of the tiers' frames.
pub(crate) fn file_len(tiers: Tiers<'_>) -> u64 {
    let tier = |frames: Option<&[u8]>| frames.map_or(0, |f| (TIER_HEAD + f.len()) as u64);
    HEADER as u64 + tier(tiers.now) + tier(tiers.default)
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"))
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes"))
}

/// The tiers of the copy `bytes`, once its header, length and digest check.
pub(crate) fn tiers(bytes: &[u8]) -> Result<Tiers<'_>, FormatError> {
    if bytes.len() < HEADER || &bytes[..8] != MAGIC {
        return Err(FormatError::NotACopy);
    }
    let format = u32_at(bytes, 8);
    if format != FORMAT {
        return Err(FormatError::Format(format));
    }
    let stage = u32_at(bytes, 12);
    if !(STAGE_4..=STAGE_5).contains(&stage) {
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
    let mut tiers = Tiers {
        stage,
        now: None,
        default: None,
    };
    let mut at = 0;
    while at < body.len() {
        if body.len() - at < TIER_HEAD {
            return Err(FormatError::Tiers);
        }
        let kind = TierKind::of_byte(body[at]).ok_or(FormatError::Tiers)?;
        let len = usize::try_from(u64_at(body, at + 1)).map_err(|_| FormatError::Tiers)?;
        let start = at + TIER_HEAD;
        let end = start.checked_add(len).ok_or(FormatError::Tiers)?;
        let frames = body.get(start..end).ok_or(FormatError::Tiers)?;
        let slot = match kind {
            TierKind::Now => &mut tiers.now,
            TierKind::Default => &mut tiers.default,
        };
        if slot.replace(frames).is_some() {
            return Err(FormatError::Tiers);
        }
        at = end;
    }
    Ok(tiers)
}
