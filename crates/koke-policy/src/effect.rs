// SPDX-License-Identifier: GPL-3.0-or-later
//! The effects the policy declares, as koke-policy takes their shape (version 4; m7-plan 4.2,
//! 4.4; m7-stage4-freeze 1.2, 1.7): a batch's `DeclareEffect` commands are checked one by one
//! ([`check`]) and kept, with the batch's resets, in their order ([`EffectChange`]) for the
//! app, which applies the batch (the set, a refused id's declaration before it kept, the
//! references between effects and rules, the whole budget: E5) and evaluates the programs
//! with koke-ir (E2). The programs stay bytes here: their types, slots and weighted cost are
//! koke-ir's to check.
//!
//! | What | Refused (`DeclarationsRefused`, kind EFFECT, INVALID, its id) when | Changed |
//! |---|---|---|
//! | the kinds | none, over [`MAX_KINDS`], or one twice | |
//! | the atoms | over [`MAX_ATOMS`], or one twice | |
//! | the cases | not 2^atoms of them, a mask twice or at or past 2^atoms | |
//! | a case's values | over [`MAX_VALUES`]; a channel twice; a user channel 0 | |
//! | a value's motion | an animation against the UI's rules; a config path not an animation's ([`crate::config_symbols`]); segments not in [`SEGMENTS`], a wait or a move over [`MAX_SEGMENT_MS`], a curve kokeWM cannot follow | an animation as the UI's (a spring's response to 0.05..=5 s, …) |
//! | a program | code over [`MAX_PROGRAM_BYTES`]; inputs over [`MAX_PROGRAM_INPUTS`]; a config path not a number's or a bool's, or over [`MAX_NAME`] bytes; the start program reading another than start symbols and config values; the frame program reading a start symbol, a simulation's symbol or a value its case does not drive | |
//! | a case's outputs | one twice (but `SHADER_PARAM`, given in order) | |
//! | the shader | a key not of [`SHADER_KEY_BYTES`]; a param NaN or infinite; params and a case's `SHADER_PARAM` outputs together over [`MAX_PLANE_SHADER_PARAMS`] (a mesh shader's 4 is the app's); `SHADER_PARAM` outputs without a shader; the old content read by an effect whose input is not OLD_AND_NEW | |
//! | the bindings | over [`MAX_BINDINGS`]; without the kind MOVE; a channel twice, or one some case does not drive; a source other than a window's drag or resize; over [`MAX_STAGES`] stages or a stage against the UI's rules; the angle (version 5: a live cursor's alone) | |
//! | the reach | NaN or infinite | clamped to 0..=[`MAX_REACH`] |
//! | `stands_for` | without `default_package`; UNSPECIFIED or NONE | |
//!
//! A `DeclareEffect` without a body forgets its id (nothing else is read).

use std::collections::BTreeSet;

use crate::check::MAX_NAME;
use crate::config_symbols::{self, ConfigKind};
use crate::contract::ui::{UiAnimation, UiInputComponent, UiInteraction};
use crate::contract::{
    DeclarationKind, DeclarationRefusal, DeclareEffect, Effect, EffectAtom, EffectBinding,
    EffectBody, EffectCase, EffectChannel, EffectId, EffectInput, EffectKind, EffectMotion,
    EffectOutput, EffectSecond, EffectSegment, EffectShader, EffectValue, IrProgram, IrSymbol,
    RefusedDeclaration,
};
use crate::limits::{
    MAX_PLANE_SHADER_PARAMS, MAX_PROGRAM_BYTES, MAX_PROGRAM_INPUTS, SHADER_KEY_BYTES,
};
use crate::transition;
use crate::ui::InvalidUi;
use crate::ui::check::{animation_of, stage_of};
pub use crate::ui::limits::{MAX_SEGMENT_MS, MAX_STAGES, SEGMENTS};

/// The most kinds an effect has.
pub const MAX_KINDS: usize = 8;

/// The most atoms an effect branches on (2^8 cases).
pub const MAX_ATOMS: usize = 8;

/// The most values a case drives.
pub const MAX_VALUES: usize = 16;

/// The most bindings a continuing effect has.
pub const MAX_BINDINGS: usize = 4;

/// The farthest an effect's drawn rectangle reaches past the hull kokeWM holds, logical px.
pub const MAX_REACH: f32 = 512.0;

/// One effect command of a batch, by its place in the batch, or the batch's
/// `ResetDeclarations` (which forgets every effect for the commands after it).
#[derive(Clone, Debug, PartialEq)]
pub enum EffectChange {
    /// `ResetDeclarations`.
    Reset,
    /// A `DeclareEffect` of the right shape, as [`check`] took it.
    Declare {
        /// Its place in the batch.
        index: u32,
        /// The declaration.
        declare: Box<DeclareEffect>,
    },
    /// A `DeclareEffect` of a wrong shape: the app keeps the declaration of `id` before it.
    Refused {
        /// Its place in the batch.
        index: u32,
        /// The effect it declared.
        id: EffectId,
        /// Why.
        why: InvalidEffect,
    },
}

impl EffectChange {
    /// The refusal as kokeWM tells the policy of it; `None` for a change taken.
    pub fn told(&self) -> Option<RefusedDeclaration> {
        let Self::Refused { index, id, why } = self else {
            return None;
        };
        Some(RefusedDeclaration {
            kind: DeclarationKind::Effect,
            index: *index,
            detail: why.to_string(),
            reason: Some(DeclarationRefusal::Invalid),
            image: Vec::new(),
            slot: None,
            declared_id: Some(id.0),
            shader: Vec::new(),
        })
    }
}

/// Why an effect's shape is refused.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum InvalidEffect {
    /// Not 1..=[`MAX_KINDS`] kinds.
    #[error("{0} kinds, not 1 to {MAX_KINDS}")]
    Kinds(usize),
    /// A kind twice.
    #[error("the kind {0:?} twice")]
    KindTwice(EffectKind),
    /// Over [`MAX_ATOMS`] atoms.
    #[error("{0} atoms, over {MAX_ATOMS}")]
    Atoms(usize),
    /// An atom twice.
    #[error("the atom {0:?} twice")]
    AtomTwice(EffectAtom),
    /// Not a case per combination of the atoms.
    #[error("{cases} cases for {atoms} atoms")]
    Cases {
        /// The cases.
        cases: usize,
        /// The atoms.
        atoms: usize,
    },
    /// Two cases of one mask.
    #[error("two cases of mask {0}")]
    MaskTwice(u32),
    /// A mask of an atom the effect does not have.
    #[error("a case of mask {0}, past its atoms")]
    MaskPastAtoms(u32),
    /// Over [`MAX_VALUES`] values in a case.
    #[error("{0} values in a case, over {MAX_VALUES}")]
    Values(usize),
    /// A channel twice in a case.
    #[error("the channel {0:?} twice in a case")]
    ChannelTwice(EffectChannel),
    /// A user channel of 0.
    #[error("a user channel of 0")]
    UserChannelZero,
    /// Not [`SEGMENTS`] segments.
    #[error("{0} segments, not 1 to 32")]
    Segments(usize),
    /// A segment's wait or move over [`MAX_SEGMENT_MS`].
    #[error("a segment of {0} ms, over {MAX_SEGMENT_MS}")]
    SegmentTooLong(u32),
    /// A curve kokeWM cannot follow.
    #[error("a curve kokeWM cannot follow: {0}")]
    BadCurve(String),
    /// An animation against the UI's rules.
    #[error("an animation: {0}")]
    Animation(InvalidUi),
    /// A program's code over [`MAX_PROGRAM_BYTES`].
    #[error("a program of {0} bytes, over {MAX_PROGRAM_BYTES}")]
    ProgramTooLong(usize),
    /// A program's inputs over [`MAX_PROGRAM_INPUTS`].
    #[error("a program of {0} inputs, over {MAX_PROGRAM_INPUTS}")]
    Inputs(usize),
    /// A config path no declaration may name.
    #[error("no config value {0:?}")]
    UnknownConfig(String),
    /// A config path of another kind than where it is.
    #[error("the config value {0:?} is of another kind")]
    ConfigOfAnotherKind(String),
    /// A config path over [`MAX_NAME`] bytes.
    #[error("a config path of {0} bytes, over {MAX_NAME}")]
    ConfigTooLong(usize),
    /// The start program reads what it cannot.
    #[error("the start program reads {0:?}")]
    NotAStartInput(IrSymbol),
    /// The frame program reads what it cannot.
    #[error("the frame program reads {0:?}")]
    NotAFrameInput(IrSymbol),
    /// The frame program reads a value its case does not drive.
    #[error("the frame program reads value {0}, which its case does not drive")]
    NoSuchValue(u32),
    /// A frame output twice.
    #[error("the output {0:?} twice")]
    OutputTwice(EffectOutput),
    /// Over [`MAX_BINDINGS`] bindings.
    #[error("{0} bindings, over {MAX_BINDINGS}")]
    Bindings(usize),
    /// Bindings of an effect that does not continue.
    #[error("bindings without the kind MOVE")]
    BindingsWithoutMove,
    /// A channel bound twice.
    #[error("the channel {0:?} bound twice")]
    BoundTwice(EffectChannel),
    /// A binding of a channel some case does not drive.
    #[error("a binding of {0:?}, which a case does not drive")]
    NotDriven(EffectChannel),
    /// A binding of an interaction that is not a window's.
    #[error("a binding of {0:?}, not a window's drag or resize")]
    NotAWindowInteraction(UiInteraction),
    /// A binding's stages against the UI's rules.
    #[error("a binding: {0}")]
    Binding(InvalidUi),
    /// The reach is NaN or infinite.
    #[error("its reach is not finite")]
    ReachNotFinite,
    /// Its shader's key is not of [`SHADER_KEY_BYTES`].
    #[error("its shader's key of {0} bytes, not {SHADER_KEY_BYTES}")]
    ShaderKeyLength(usize),
    /// A static param of its shader is NaN or infinite.
    #[error("a param of its shader is not finite")]
    ShaderParamNotFinite,
    /// Its shader's static params and a case's `SHADER_PARAM` outputs together are over
    /// [`MAX_PLANE_SHADER_PARAMS`].
    #[error("{0} user values of its shader, over {MAX_PLANE_SHADER_PARAMS}")]
    ShaderParams(usize),
    /// A case gives `SHADER_PARAM` outputs, and the effect has no shader.
    #[error("a SHADER_PARAM output without a shader")]
    ShaderParamWithoutShader,
    /// Its shader reads the old content, and the effect does not draw from the old and the new.
    #[error("its shader reads the old content, and its input is not OLD_AND_NEW")]
    OldWithoutOldContent,
    /// `stands_for` outside the default package.
    #[error("it stands for a built-in effect outside the default package")]
    StandsForOutsideTheDefaultPackage,
    /// `stands_for` of no built-in effect.
    #[error("it stands for {0:?}")]
    StandsFor(Effect),
}

/// `declare` as kokeWM takes its shape (the module's table): clamped, or why not.
pub fn check(declare: DeclareEffect) -> Result<DeclareEffect, InvalidEffect> {
    let DeclareEffect {
        id,
        body,
        default_package,
        stands_for,
    } = declare;
    let Some(body) = body else {
        return Ok(DeclareEffect {
            id,
            body: None,
            default_package,
            stands_for,
        });
    };
    match stands_for {
        Some(effect @ (Effect::Unspecified | Effect::None)) => {
            return Err(InvalidEffect::StandsFor(effect));
        }
        Some(_) if !default_package => {
            return Err(InvalidEffect::StandsForOutsideTheDefaultPackage);
        }
        _ => {}
    }
    Ok(DeclareEffect {
        id,
        body: Some(body_of(body)?),
        default_package,
        stands_for,
    })
}

fn body_of(body: EffectBody) -> Result<EffectBody, InvalidEffect> {
    let EffectBody {
        kinds,
        atoms,
        cases,
        input,
        reach,
        fallback,
        shader,
        bindings,
    } = body;
    if kinds.is_empty() || kinds.len() > MAX_KINDS {
        return Err(InvalidEffect::Kinds(kinds.len()));
    }
    once(&kinds, InvalidEffect::KindTwice)?;
    if atoms.len() > MAX_ATOMS {
        return Err(InvalidEffect::Atoms(atoms.len()));
    }
    once(&atoms, InvalidEffect::AtomTwice)?;
    let combinations = 1_u32 << atoms.len();
    if cases.len() != combinations as usize {
        return Err(InvalidEffect::Cases {
            cases: cases.len(),
            atoms: atoms.len(),
        });
    }
    let mut masks = BTreeSet::new();
    for case in &cases {
        if case.mask >= combinations {
            return Err(InvalidEffect::MaskPastAtoms(case.mask));
        }
        if !masks.insert(case.mask) {
            return Err(InvalidEffect::MaskTwice(case.mask));
        }
    }
    let cases = cases
        .into_iter()
        .map(case_of)
        .collect::<Result<Vec<_>, _>>()?;
    bindings_of(&bindings, &kinds, &cases)?;
    shader_of(shader.as_ref(), input, &cases)?;
    if !reach.is_finite() {
        return Err(InvalidEffect::ReachNotFinite);
    }
    Ok(EffectBody {
        kinds,
        atoms,
        cases,
        input,
        reach: reach.clamp(0.0, MAX_REACH),
        fallback,
        shader,
        bindings,
    })
}

/// The effect's shader against its input and cases (m7-stage4-freeze 1.2, 1.5): a 32-byte key,
/// finite static params, and at most [`MAX_PLANE_SHADER_PARAMS`] user values with any case's
/// `SHADER_PARAM` outputs (a mesh shader's 4 is the app's, which knows the kind by the key).
fn shader_of(
    shader: Option<&EffectShader>,
    input: EffectInput,
    cases: &[EffectCase],
) -> Result<(), InvalidEffect> {
    let animated = cases
        .iter()
        .map(|c| {
            c.outputs
                .iter()
                .filter(|o| **o == EffectOutput::ShaderParam)
                .count()
        })
        .max()
        .unwrap_or(0);
    let Some(shader) = shader else {
        return if animated > 0 {
            Err(InvalidEffect::ShaderParamWithoutShader)
        } else {
            Ok(())
        };
    };
    if shader.key.len() != SHADER_KEY_BYTES {
        return Err(InvalidEffect::ShaderKeyLength(shader.key.len()));
    }
    if shader.params.iter().any(|p| !p.is_finite()) {
        return Err(InvalidEffect::ShaderParamNotFinite);
    }
    let values = shader.params.len() + animated;
    if values > MAX_PLANE_SHADER_PARAMS {
        return Err(InvalidEffect::ShaderParams(values));
    }
    if shader.second == Some(EffectSecond::Old) && input != EffectInput::OldAndNew {
        return Err(InvalidEffect::OldWithoutOldContent);
    }
    Ok(())
}

/// `Ok` when no item of `items` is there twice; else `twice` of the first that is.
fn once<T: Copy + Eq + std::hash::Hash>(
    items: &[T],
    twice: impl Fn(T) -> InvalidEffect,
) -> Result<(), InvalidEffect> {
    let mut seen = std::collections::HashSet::new();
    match items.iter().find(|item| !seen.insert(**item)) {
        Some(item) => Err(twice(*item)),
        None => Ok(()),
    }
}

fn case_of(case: EffectCase) -> Result<EffectCase, InvalidEffect> {
    let EffectCase {
        mask,
        start,
        values,
        frame,
        outputs,
    } = case;
    if values.len() > MAX_VALUES {
        return Err(InvalidEffect::Values(values.len()));
    }
    let channels: Vec<EffectChannel> = values.iter().map(|v| v.channel).collect();
    once(&channels, InvalidEffect::ChannelTwice)?;
    if channels.contains(&EffectChannel::User(0)) {
        return Err(InvalidEffect::UserChannelZero);
    }
    program_of(&start, |symbol| match symbol {
        IrSymbol::Start(_) | IrSymbol::Config(_) => Ok(()),
        other => Err(InvalidEffect::NotAStartInput(other.clone())),
    })?;
    program_of(&frame, |symbol| match symbol {
        IrSymbol::Start(_)
        | IrSymbol::Simulation(_)
        | IrSymbol::Overview(_)
        | IrSymbol::OverviewValue(_) => Err(InvalidEffect::NotAFrameInput(symbol.clone())),
        IrSymbol::Driven(at) if *at as usize >= values.len() => {
            Err(InvalidEffect::NoSuchValue(*at))
        }
        _ => Ok(()),
    })?;
    let named: Vec<EffectOutput> = outputs
        .iter()
        .copied()
        .filter(|o| *o != EffectOutput::ShaderParam)
        .collect();
    once(&named, InvalidEffect::OutputTwice)?;
    let values = values
        .into_iter()
        .map(value_of)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(EffectCase {
        mask,
        start,
        values,
        frame,
        outputs,
    })
}

/// `program`'s size and inputs, each input as `reads` takes it (config paths checked here).
fn program_of(
    program: &IrProgram,
    reads: impl Fn(&IrSymbol) -> Result<(), InvalidEffect>,
) -> Result<(), InvalidEffect> {
    if program.code.len() > MAX_PROGRAM_BYTES {
        return Err(InvalidEffect::ProgramTooLong(program.code.len()));
    }
    if program.inputs.len() > MAX_PROGRAM_INPUTS {
        return Err(InvalidEffect::Inputs(program.inputs.len()));
    }
    for symbol in &program.inputs {
        reads(symbol)?;
        if let IrSymbol::Config(path) = symbol {
            config_of(path, |kind| {
                matches!(kind, ConfigKind::Number | ConfigKind::Bool)
            })?;
        }
    }
    Ok(())
}

/// `path` when it names a config value that `fits`.
fn config_of(path: &str, fits: impl Fn(ConfigKind) -> bool) -> Result<(), InvalidEffect> {
    if path.len() > MAX_NAME {
        return Err(InvalidEffect::ConfigTooLong(path.len()));
    }
    match config_symbols::kind_of(path) {
        None => Err(InvalidEffect::UnknownConfig(path.to_owned())),
        Some(kind) if !fits(kind) => Err(InvalidEffect::ConfigOfAnotherKind(path.to_owned())),
        Some(_) => Ok(()),
    }
}

fn value_of(value: EffectValue) -> Result<EffectValue, InvalidEffect> {
    let animation = |a: UiAnimation| animation_of(a).map_err(InvalidEffect::Animation);
    let motion = match value.motion {
        EffectMotion::Animation(a) => EffectMotion::Animation(animation(a)?),
        EffectMotion::FromTrigger(a) => EffectMotion::FromTrigger(animation(a)?),
        EffectMotion::FromConfig(path) => {
            config_of(&path, |kind| kind == ConfigKind::Animation)?;
            EffectMotion::FromConfig(path)
        }
        EffectMotion::Segments(segments) => EffectMotion::Segments(segments_of(segments)?),
    };
    Ok(EffectValue { motion, ..value })
}

fn segments_of(segments: Vec<EffectSegment>) -> Result<Vec<EffectSegment>, InvalidEffect> {
    if !SEGMENTS.contains(&segments.len()) {
        return Err(InvalidEffect::Segments(segments.len()));
    }
    segments
        .into_iter()
        .map(|segment| {
            let EffectSegment {
                delay_ms,
                duration_ms,
                to,
                curve,
            } = segment;
            if let Some(over) = [delay_ms, duration_ms]
                .into_iter()
                .find(|ms| *ms > MAX_SEGMENT_MS)
            {
                return Err(InvalidEffect::SegmentTooLong(over));
            }
            let curve = curve
                .map(transition::checked_curve)
                .transpose()
                .map_err(|why| InvalidEffect::BadCurve(why.to_string()))?;
            Ok(EffectSegment {
                delay_ms,
                duration_ms,
                to,
                curve,
            })
        })
        .collect()
}

fn bindings_of(
    bindings: &[EffectBinding],
    kinds: &[EffectKind],
    cases: &[EffectCase],
) -> Result<(), InvalidEffect> {
    if bindings.is_empty() {
        return Ok(());
    }
    if bindings.len() > MAX_BINDINGS {
        return Err(InvalidEffect::Bindings(bindings.len()));
    }
    if !kinds.contains(&EffectKind::Move) {
        return Err(InvalidEffect::BindingsWithoutMove);
    }
    let channels: Vec<EffectChannel> = bindings.iter().map(|b| b.channel).collect();
    once(&channels, InvalidEffect::BoundTwice)?;
    for binding in bindings {
        let driven = |case: &EffectCase| case.values.iter().any(|v| v.channel == binding.channel);
        if !cases.iter().all(driven) {
            return Err(InvalidEffect::NotDriven(binding.channel));
        }
        if !matches!(
            binding.source,
            UiInteraction::WindowDrag | UiInteraction::WindowResize
        ) {
            return Err(InvalidEffect::NotAWindowInteraction(binding.source));
        }
        if binding.stages.len() > MAX_STAGES {
            return Err(InvalidEffect::Binding(InvalidUi::TooManyStages(
                binding.stages.len(),
            )));
        }
        if binding.component == UiInputComponent::Angle {
            return Err(InvalidEffect::Binding(InvalidUi::Angle(
                crate::ui::check::ANGLE_OUTSIDE_LIVE_CURSOR,
            )));
        }
        for stage in &binding.stages {
            stage_of(stage).map_err(InvalidEffect::Binding)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
