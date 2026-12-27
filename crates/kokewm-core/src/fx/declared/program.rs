// SPDX-License-Identifier: GPL-3.0-or-later
//! A declared effect as fx runs it: its vocabulary (fx's, not the contract's: the app maps
//! the contract onto it) and its checked programs.

use std::collections::BTreeMap;
use std::time::Duration;

use koke_anim::Curve;
use koke_ir::{CaseTable, Entry, EntrySpec, Input, Interface, Phase, Program, Slot, Stores, Ty};
use koke_ui::animate::Precision;
use koke_ui::{Animation, BindingSource, InputComponent, Stage};
use thiserror::Error;

use super::start::StartSymbol;
use crate::fx::EffectKind;

/// The cost cap of an effect's program, in koke-ir's units (m7-plan 4.3; the contract's
/// `MAX_EFFECT_COST`).
pub(crate) const COST_CAP: u32 = 4096;

/// What triggers an effect.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Open,
    Close,
    Minimize,
    Restore,
    State,
    GroupSwitch,
    /// While the window is moved or resized (a continuing effect).
    Move,
}

/// A discrete fact an effect branches on.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Atom {
    HasTarget,
    Maximized,
    Fullscreen,
    Dialog,
}

/// A value fx gives a frame program every frame.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FrameSymbol {
    /// Seconds since the effect started.
    Time,
    /// The bound channel's reading across (the first binding of the X component).
    DragX,
    /// Down (the first binding of the Y component).
    DragY,
    /// Its rate across, a second.
    DragVelocityX,
    /// Its rate down, a second.
    DragVelocityY,
}

/// Where a program's input comes from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Source {
    /// A start symbol (start programs only).
    Start(StartSymbol),
    /// A frame symbol (frame programs only).
    Frame(FrameSymbol),
    /// A driven value, by its place in the case's values (frame programs only).
    Driven(usize),
    /// A start output, by its place (frame programs only).
    StartOutput(usize),
    /// A config.toml value by its path, resolved when the effect starts ([`ConfigTable`]).
    Config(String),
}

/// A field of the look a frame program gives.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Output {
    DrawnLeft,
    DrawnTop,
    DrawnRight,
    DrawnBottom,
    Alpha,
    /// Radians, added to the window's own rotation.
    Rotation,
    /// The squeeze toward the target: 0 none, 1 all the way.
    Squeeze,
    /// The crossfade from the old content: 0 old, 1 new.
    Crossfade,
    /// A user shader's animated value (`SHADER_PARAM`), read once the user shader draws
    /// (wave G's JOIN; until then not drawn).
    ShaderParam,
}

/// The window's look channels (the built-in effects' values: `fx::look::Look`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LookChannel {
    Scale,
    Alpha,
    Squeeze,
    Zap,
}

impl LookChannel {
    /// The unit the built-in transitions move the channel in, so that a declared effect
    /// carries a built-in one's value on its channel only with the same precision.
    pub(crate) fn precision(self) -> Precision {
        match self {
            Self::Scale => Precision::Scale,
            Self::Alpha | Self::Squeeze | Self::Zap => Precision::Fraction,
        }
    }
}

/// A driven value's channel: what an interruption carries a value on.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Channel {
    Look(LookChannel),
    /// The user's key, 1 or more.
    User(u32),
}

/// How a driven value moves.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Motion {
    /// A spring, a timed curve or none.
    Animation(Animation),
    /// A config.toml animation by its path, resolved when the effect starts.
    FromConfig(String),
    /// The trigger's resolved duration and curve (one segment of that duration, which may be
    /// longer than koke-ui's timed motion); this when there is none.
    FromTrigger(Animation),
    /// Segments in order: each waits after the one before ends and moves to its target.
    Segments(Vec<SegmentParts>),
}

/// One segment of a driven value's motion.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SegmentParts {
    pub(crate) delay: Duration,
    /// Zero: a jump.
    pub(crate) duration: Duration,
    /// The start output it moves to.
    pub(crate) to: usize,
    pub(crate) curve: Curve,
}

/// One driven value of a case.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ValueParts {
    pub(crate) channel: Channel,
    /// How it lands, and the channel's unit.
    pub(crate) precision: Precision,
    /// The start outputs of its ends and starting velocity (none: 0), by place.
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) velocity: Option<usize>,
    pub(crate) motion: Motion,
}

/// A continuing effect's binding: the channel the interaction drives while it holds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BindingParts {
    pub(crate) channel: Channel,
    /// A window's drag or resize.
    pub(crate) source: BindingSource,
    pub(crate) component: InputComponent,
    pub(crate) stages: Vec<Stage>,
}

/// A program as declared: KIR1's bytes and where each input comes from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProgramParts {
    pub(crate) code: Vec<u8>,
    pub(crate) inputs: Vec<Source>,
}

/// One combination of the atoms.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CaseParts {
    pub(crate) mask: u32,
    pub(crate) start: ProgramParts,
    pub(crate) values: Vec<ValueParts>,
    pub(crate) frame: ProgramParts,
    pub(crate) outputs: Vec<Output>,
}

/// The config.toml values a declaration may name, by their paths (the app makes it from
/// its configuration, again on each reload: m7-plan 4.2, J-5682).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ConfigTable {
    numbers: BTreeMap<String, f64>,
    animations: BTreeMap<String, Animation>,
}

impl ConfigTable {
    /// The number (a bool: 1 or 0) at `path` is `value`.
    pub(crate) fn set_number(&mut self, path: &str, value: f64) {
        self.numbers.insert(path.into(), value);
    }

    /// The animation at `path` is `animation`.
    pub(crate) fn set_animation(&mut self, path: &str, animation: Animation) {
        self.animations.insert(path.into(), animation);
    }

    /// The number at `path`; NaN for a path the table lacks (a start that drives a value
    /// with it faults: the window changes at once).
    pub(crate) fn number(&self, path: &str) -> f64 {
        self.numbers.get(path).copied().unwrap_or(f64::NAN)
    }

    /// The animation at `path`; none for a path the table lacks.
    pub(crate) fn animation(&self, path: &str) -> Animation {
        self.animations
            .get(path)
            .cloned()
            .unwrap_or(Animation::None)
    }
}

/// A declared effect as the app hands it to fx.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EffectParts {
    pub(crate) kinds: Vec<Kind>,
    pub(crate) atoms: Vec<Atom>,
    pub(crate) cases: Vec<CaseParts>,
    /// Logical px past the hull of the rectangles kokeWM holds for the effect, 0..=512.
    pub(crate) reach: f64,
    /// The effect that runs instead when this one may not (the CPU watch stopped it).
    pub(crate) fallback: Option<u32>,
    pub(crate) bindings: Vec<BindingParts>,
    /// The user's shader it draws with (m7-plan 4.7); `None`: the built-in paths.
    pub(crate) shader: Option<ShaderParts>,
}

/// A declared effect's shader (`EffectShader`): its key, its static values, what binding 1
/// reads.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShaderParts {
    pub(crate) key: [u8; 32],
    pub(crate) params: Vec<f32>,
    pub(crate) second: Option<crate::fx::ShaderSecond>,
}

/// Why fx does not take a declared effect.
#[derive(Clone, Debug, PartialEq, Error)]
pub(crate) enum DeclaredError {
    /// The cases do not cover the atoms.
    #[error("the cases: {0}")]
    Cases(#[from] koke_ir::CaseError),
    /// koke-ir refused a program.
    #[error("case {case} {program} program: {error}")]
    Program {
        case: u32,
        program: &'static str,
        error: koke_ir::IrError,
    },
    /// A program's head says no slot count.
    #[error("case {case} {program} program: no head")]
    Head { case: u32, program: &'static str },
    /// A place out of the program's range, or an input of the other program's kind.
    #[error("case {case}: {what}")]
    Place { case: u32, what: String },
}

/// One case, checked.
#[derive(Debug)]
pub(crate) struct Case {
    pub(crate) start: Program,
    pub(crate) start_entry: Entry,
    pub(crate) start_inputs: Vec<Source>,
    pub(crate) values: Vec<ValueParts>,
    pub(crate) frame: Program,
    pub(crate) frame_entry: Entry,
    pub(crate) frame_inputs: Vec<Source>,
    pub(crate) outputs: Vec<Output>,
}

/// A declared effect fx may run: its programs checked.
#[derive(Debug)]
pub(crate) struct DeclaredEffect {
    pub(crate) id: u32,
    pub(crate) revision: u64,
    pub(crate) kinds: Vec<Kind>,
    pub(crate) atoms: Vec<Atom>,
    pub(crate) table: CaseTable,
    pub(crate) cases: Vec<Case>,
    pub(crate) reach: f64,
    pub(crate) fallback: Option<u32>,
    pub(crate) bindings: Vec<BindingParts>,
    /// The user's shader it draws with.
    pub(crate) shader: Option<ShaderParts>,
    /// The built-in effect it stands for, if it is the default package's (its conventions:
    /// m7-stage4-freeze 1.2's notes).
    pub(crate) stands_for: Option<EffectKind>,
}

impl DeclaredEffect {
    /// Checks `parts`, declaration `id`'s of `revision`: every case's programs against the
    /// inputs and slots fx gives them (a start program stores every start output once, and
    /// is watched on the driven values' places only; a frame program stores every output
    /// once, and fx checks what it gives), each within [`COST_CAP`].
    pub(crate) fn compile(
        id: u32,
        revision: u64,
        parts: EffectParts,
    ) -> Result<DeclaredEffect, DeclaredError> {
        let masks: Vec<u32> = parts.cases.iter().map(|c| c.mask).collect();
        let atoms = u32::try_from(parts.atoms.len()).unwrap_or(u32::MAX);
        let table = CaseTable::new(atoms, &masks)?;
        let cases = parts
            .cases
            .into_iter()
            .map(compile_case)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(DeclaredEffect {
            id,
            revision,
            kinds: parts.kinds,
            atoms: parts.atoms,
            table,
            cases,
            reach: if parts.reach.is_finite() {
                parts.reach.clamp(0.0, 512.0)
            } else {
                0.0
            },
            fallback: parts.fallback,
            bindings: parts.bindings,
            shader: parts.shader,
            stands_for: None,
        })
    }

    /// It, as the default package's effect standing for the built-in `effect`.
    pub(crate) fn standing_for(self, effect: EffectKind) -> Self {
        Self {
            stands_for: Some(effect),
            ..self
        }
    }

    /// Whether it draws a ghost with all of its look (its squeeze, its turn, its shader): a
    /// policy's own effect. The default package's declare every output to go on from an
    /// interrupted look (J-6170), and only move, scale and fade a ghost, as the built-ins they
    /// stand for do.
    pub(crate) fn shapes_ghosts(&self) -> bool {
        self.stands_for.is_none()
    }

    /// Whether it bends a ghost on a mesh: it shapes ghosts, and squeezes.
    pub(crate) fn bends_ghosts(&self) -> bool {
        let mut cases = self.cases.iter();
        self.shapes_ghosts() && cases.any(|case| case.outputs.contains(&Output::Squeeze))
    }

    /// Whether the glasses of a ghost it draws blur through masks: it bends the ghost, or a
    /// shader draws it. Not by one that reads what is behind the window on its plane: nothing is
    /// behind a mask.
    pub(crate) fn masks_ghosts(&self) -> bool {
        let tells = |shader: &ShaderParts| shader.second != Some(crate::fx::ShaderSecond::Backdrop);
        let shaded = self.shader.as_ref().is_some_and(tells);
        self.bends_ghosts() || (self.shapes_ghosts() && shaded)
    }

    /// Whether `kind` triggers it.
    pub(crate) fn runs_on(&self, kind: Kind) -> bool {
        self.kinds.contains(&kind)
    }
}

/// The slot count a KIR1 program's head gives.
fn slot_count(code: &[u8]) -> Option<usize> {
    let head = code.get(..6)?;
    (head[..4] == *b"KIR1").then(|| usize::from(u16::from_le_bytes([head[4], head[5]])))
}

/// The places of the start outputs the driven values read: their ends, velocities and
/// segments' targets, which the start program must give finite (J-5650).
fn driven_places(values: &[ValueParts]) -> usize {
    values
        .iter()
        .flat_map(|v| {
            let segments = match &v.motion {
                Motion::Segments(segments) => segments.iter().map(|s| s.to).collect(),
                _ => Vec::new(),
            };
            [v.from, v.to].into_iter().chain(v.velocity).chain(segments)
        })
        .map(|place| place + 1)
        .max()
        .unwrap_or(0)
}

fn compile_case(case: CaseParts) -> Result<Case, DeclaredError> {
    let mask = case.mask;
    let place = |what: String| DeclaredError::Place { case: mask, what };
    let starts = slot_count(&case.start.code).ok_or(DeclaredError::Head {
        case: mask,
        program: "start",
    })?;
    let driven = driven_places(&case.values);
    if driven > starts {
        return Err(place(format!(
            "a driven value reads start output {} of {starts}",
            driven - 1
        )));
    }
    let named = |i: usize, prefix: &str| format!("{prefix} {i}");
    let mut start_inputs = Vec::new();
    for (i, source) in case.start.inputs.iter().enumerate() {
        match source {
            Source::Start(_) | Source::Config(_) => {
                start_inputs.push(Input::start(&named(i, "input")))
            }
            other => return Err(place(format!("the start program reads {other:?}"))),
        }
    }
    let start_interface = Interface::new(
        start_inputs,
        (0..starts)
            .map(|i| Slot::new(&named(i, "start output"), Ty::F64))
            .collect(),
        vec![
            EntrySpec::new("start", Phase::Start, Stores::EverySlot, COST_CAP)
                .watch_slots(0..driven),
        ],
    )
    .map_err(|error| DeclaredError::Program {
        case: mask,
        program: "start",
        error,
    })?;
    let mut frame_inputs = Vec::new();
    for (i, source) in case.frame.inputs.iter().enumerate() {
        let name = named(i, "input");
        match source {
            Source::Frame(_) => frame_inputs.push(Input::frame(&name)),
            Source::Driven(v) if *v < case.values.len() => frame_inputs.push(Input::frame(&name)),
            Source::StartOutput(s) if *s < starts => frame_inputs.push(Input::start(&name)),
            Source::Config(_) => frame_inputs.push(Input::start(&name)),
            other => return Err(place(format!("the frame program reads {other:?}"))),
        }
    }
    let frame_interface = Interface::new(
        frame_inputs,
        (0..case.outputs.len())
            .map(|i| Slot::new(&named(i, "output"), Ty::F64))
            .collect(),
        vec![
            EntrySpec::new("frame", Phase::Frame, Stores::EverySlot, COST_CAP)
                .without_finite_watch(),
        ],
    )
    .map_err(|error| DeclaredError::Program {
        case: mask,
        program: "frame",
        error,
    })?;
    let checked = |code: &[u8], interface: &Interface, program: &'static str| {
        Program::check(code, interface).map_err(|error| DeclaredError::Program {
            case: mask,
            program,
            error,
        })
    };
    let start = checked(&case.start.code, &start_interface, "start")?;
    let frame = checked(&case.frame.code, &frame_interface, "frame")?;
    let entry = |program: &Program, name: &'static str| {
        program.entry(name).ok_or(DeclaredError::Head {
            case: mask,
            program: name,
        })
    };
    Ok(Case {
        start_entry: entry(&start, "start")?,
        frame_entry: entry(&frame, "frame")?,
        start,
        start_inputs: case.start.inputs,
        values: case.values,
        frame,
        frame_inputs: case.frame.inputs,
        outputs: case.outputs,
    })
}
