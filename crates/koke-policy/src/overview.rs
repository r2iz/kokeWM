// SPDX-License-Identifier: GPL-3.0-or-later
//! The overview modes the policy declares, as koke-policy takes their shape (version 4;
//! m7-plan 4.6; m7-stage4-freeze 1.4, 1.7): a batch's `DeclareOverview` commands are checked
//! one by one ([`check`]) and kept, with the batch's resets, in their order
//! ([`OverviewChange`]) for the app, which applies the batch (the set and its count of
//! [`MAX_OVERVIEW_MODES`]), checks the programs with koke-ir (their types, their outputs
//! against the nodes' places, the weighted cost of each and of the mode after its expansion,
//! [`MAX_OVERVIEW_TOTAL_COST`]: the programs stay bytes here) and runs the modes.
//!
//! | What | Refused (`DeclarationsRefused`, INVALID) when | Changed |
//! |---|---|---|
//! | the revision | 0 with a body | |
//! | the entry | none; a key, its modifiers or its config action over [`MAX_NAME`] bytes, or empty; a pointer button not BTN_LEFT, BTN_RIGHT or BTN_MIDDLE | |
//! | the questions | a group switch cause not EXPO or CUBE; an activation source not OVERVIEW or SWITCHER (J-5392) | |
//! | the nodes | over [`MAX_TEMPLATES`] | |
//! | the frame program | none; code over [`MAX_PROGRAM_BYTES`]; inputs over [`MAX_PROGRAM_INPUTS`]; an input not an overview symbol, a driven value of the mode or a config number or bool; a driven value past the mode's | |
//! | the inputs | over [`MAX_OVERVIEW_INPUTS`]; a key over [`MAX_NAME`] bytes, or empty; a click on no node; no action | |
//! | an action | a step of 0; a number of 0 | |
//! | a drop (version 5) | on a place that is not a `for_each` GROUP template; in a mode of another source than GROUP_GRID; a second one; in a mode with a drag; an action other than `send_window { dragged, to_under_pointer }` (`follow` either way) | |
//! | a send (version 5) | without its window or its group; the dragged window outside a drop; the window or the group under the pointer, or the chosen group, in a mode of no group source; the chosen window in a mode of no window source; a number outside 1..=[`MAX_ITEMS`]; a drag's release's | |
//! | the drag | a scale, clamp, snap or period not finite; a clamp's min over its max; a snap or period not above 0; a snap without its motion | |
//! | the wheel | a step, min or max not finite; min over max | |
//! | the motions | no opening motion; a spring or a curve the UI refuses | as the UI's: clamped |
//! | the driven values | over [`MAX_MODE_VALUES`] of the mode or [`MAX_ITEM_VALUES`] of an item; no target or no animation; a target's code or inputs over the caps; a target that reads a driven value | |
//! | a config path | over [`MAX_NAME`] bytes; one kokeWM does not know; of another kind than its field's (a colour over the background, an animation over a motion, a number over a scale or a step); the snap motion's too when the drag does not snap | |
//!
//! A `DeclareOverview` without a body forgets its id (nothing else is read). A refused
//! declaration is told as kind OVERVIEW at its place in the batch with its id.

use crate::check::MAX_NAME;
use crate::config_symbols::{self, ConfigKind};
use crate::contract::ui::UiAnimation;
use crate::contract::{
    ActivationSource, DeclarationKind, DeclarationRefusal, DeclareOverview, GroupSwitchCause,
    IrProgram, IrSymbol, OverviewAction, OverviewBody, OverviewDrag, OverviewEntry, OverviewModeId,
    OverviewNode, OverviewOpener, OverviewSend, OverviewSendTarget, OverviewSendWindow,
    OverviewSnap, OverviewSource, OverviewTrigger, OverviewValue, OverviewView, OverviewWheel,
    RefusedDeclaration,
};
pub use crate::limits::{MAX_OVERVIEW_INPUTS, MAX_OVERVIEW_MODES, MAX_OVERVIEW_TOTAL_COST};
use crate::limits::{MAX_PROGRAM_BYTES, MAX_PROGRAM_INPUTS};
use crate::ui::check::animation_of;

/// The node templates of one mode.
pub const MAX_TEMPLATES: usize = 64;

/// The items kokeWM draws of one `for_each` template (more are not drawn).
pub const MAX_ITEMS: usize = 64;

/// The driven values of one mode.
pub const MAX_MODE_VALUES: usize = 8;

/// The driven values of one item.
pub const MAX_ITEM_VALUES: usize = 4;

/// The buttons a pointer entry may hold: BTN_LEFT, BTN_RIGHT, BTN_MIDDLE.
pub const ENTRY_BUTTONS: [u32; 3] = [0x110, 0x111, 0x112];

/// One overview command of a batch, by its place in the batch, or the batch's
/// `ResetDeclarations` (which forgets every mode for the commands after it).
#[derive(Clone, Debug, PartialEq)]
pub enum OverviewChange {
    /// `ResetDeclarations`.
    Reset,
    /// A `DeclareOverview` of the right shape, as [`check`] took it.
    Declare {
        /// Its place in the batch.
        index: u32,
        /// The declaration.
        declare: Box<DeclareOverview>,
    },
    /// A `DeclareOverview` of a wrong shape: the app keeps the declaration of `id` before it.
    Refused {
        /// Its place in the batch.
        index: u32,
        /// The mode it declared.
        id: OverviewModeId,
        /// Why.
        why: InvalidOverview,
    },
}

impl OverviewChange {
    /// The refusal as kokeWM tells the policy of it; `None` for a change taken.
    pub fn told(&self) -> Option<RefusedDeclaration> {
        let Self::Refused { index, id, why } = self else {
            return None;
        };
        Some(RefusedDeclaration {
            kind: DeclarationKind::Overview,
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

/// Why an overview mode's shape is refused.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum InvalidOverview {
    /// A body with revision 0.
    #[error("a body of revision 0")]
    NoRevision,
    /// No entry.
    #[error("no entry")]
    NoEntry,
    /// A key, modifiers, a config action or a path empty or over [`MAX_NAME`] bytes.
    #[error("{what} of {bytes} bytes, not 1 to {MAX_NAME}")]
    Name {
        /// What it names.
        what: &'static str,
        /// Its bytes.
        bytes: usize,
    },
    /// A pointer entry's button not one of [`ENTRY_BUTTONS`].
    #[error("the pointer button {0:#x}, not BTN_LEFT, BTN_RIGHT or BTN_MIDDLE")]
    Button(u32),
    /// Over [`MAX_TEMPLATES`] node templates.
    #[error("{0} node templates, over {MAX_TEMPLATES}")]
    Templates(usize),
    /// No frame program.
    #[error("no frame program")]
    NoFrame,
    /// A program's code over [`MAX_PROGRAM_BYTES`].
    #[error("a {program} program of {bytes} bytes, over {MAX_PROGRAM_BYTES}")]
    ProgramTooLong {
        /// Which program.
        program: &'static str,
        /// Its code's bytes.
        bytes: usize,
    },
    /// A program's inputs over [`MAX_PROGRAM_INPUTS`].
    #[error("a {program} program of {count} inputs, over {MAX_PROGRAM_INPUTS}")]
    ProgramInputs {
        /// Which program.
        program: &'static str,
        /// Its inputs.
        count: usize,
    },
    /// A program reads what it cannot.
    #[error("the {program} program reads {symbol:?}")]
    NotAnOverviewInput {
        /// Which program.
        program: &'static str,
        /// What it reads.
        symbol: IrSymbol,
    },
    /// The frame program reads a driven value the mode does not have.
    #[error("the frame program reads driven value {0}, past the mode's")]
    NoSuchValue(u32),
    /// Over [`MAX_OVERVIEW_INPUTS`] inputs.
    #[error("{0} inputs, over {MAX_OVERVIEW_INPUTS}")]
    Inputs(usize),
    /// A click on a node the mode does not have.
    #[error("a click on node {0}, past the templates")]
    NoSuchNode(u32),
    /// An input without an action.
    #[error("input {0} has no action")]
    NoAction(usize),
    /// A step of 0 or a number of 0.
    #[error("the action {0:?} moves nowhere")]
    Nowhere(OverviewAction),
    /// A drag's or a wheel's number not finite.
    #[error("{0} is not finite")]
    NotFinite(&'static str),
    /// A clamp's least value over its most.
    #[error("{0}'s least value is over its most")]
    Reversed(&'static str),
    /// A snap's multiple or a paging's period not above 0.
    #[error("{0} is not above 0")]
    NotAbove0(&'static str),
    /// A drag that snaps without a snap motion.
    #[error("a snap without its motion")]
    NoSnapMotion,
    /// No opening motion.
    #[error("no opening motion")]
    NoOpenMotion,
    /// A motion the UI refuses.
    #[error("{0}")]
    Animation(crate::ui::InvalidUi),
    /// Over [`MAX_MODE_VALUES`] or [`MAX_ITEM_VALUES`] driven values.
    #[error("{count} {which} values, over {cap}")]
    Values {
        /// `"mode"` or `"item"`.
        which: &'static str,
        /// How many.
        count: usize,
        /// The cap.
        cap: usize,
    },
    /// A driven value without its target or animation.
    #[error("a driven value has no {0}")]
    IncompleteValue(&'static str),
    /// A config path no declaration may name.
    #[error("no config value {0:?}")]
    UnknownConfig(String),
    /// A config path of another kind than its field's.
    #[error("the config value {0:?} is of another kind")]
    ConfigOfAnotherKind(String),
    /// A group switch cause no overview asks with (J-5392: EXPO or CUBE).
    #[error("the group switch cause {0:?}, not EXPO or CUBE")]
    GroupCause(GroupSwitchCause),
    /// An activation source no overview asks with (J-5392: OVERVIEW or SWITCHER).
    #[error("the activation source {0:?}, not OVERVIEW or SWITCHER")]
    WindowSource(ActivationSource),
    /// A drop against its rules (m8-stage5-freeze 1.5). Version 5.
    #[error("a drop {0}")]
    Drop(&'static str),
    /// A send against its rules (m8-stage5-freeze 1.5). Version 5.
    #[error("a send {0}")]
    Send(&'static str),
}

/// `declare` as kokeWM takes its shape (the module's table): normalized, or why not.
pub fn check(declare: DeclareOverview) -> Result<DeclareOverview, InvalidOverview> {
    let Some(body) = declare.body else {
        return Ok(declare);
    };
    if declare.revision == 0 {
        return Err(InvalidOverview::NoRevision);
    }
    Ok(DeclareOverview {
        body: Some(body_of(body)?),
        ..declare
    })
}

fn body_of(body: OverviewBody) -> Result<OverviewBody, InvalidOverview> {
    entry_of(body.entry.as_ref().ok_or(InvalidOverview::NoEntry)?)?;
    if !matches!(
        body.group_cause,
        GroupSwitchCause::Expo | GroupSwitchCause::Cube
    ) {
        return Err(InvalidOverview::GroupCause(body.group_cause));
    }
    if !matches!(
        body.window_source,
        ActivationSource::Overview | ActivationSource::Switcher
    ) {
        return Err(InvalidOverview::WindowSource(body.window_source));
    }
    if body.nodes.len() > MAX_TEMPLATES {
        return Err(InvalidOverview::Templates(body.nodes.len()));
    }
    for (which, values, cap) in [
        ("mode", &body.mode_values, MAX_MODE_VALUES),
        ("item", &body.item_values, MAX_ITEM_VALUES),
    ] {
        if values.len() > cap {
            return Err(InvalidOverview::Values {
                which,
                count: values.len(),
                cap,
            });
        }
    }
    let values = body.mode_values.len() + body.item_values.len();
    let frame = body.frame.as_ref().ok_or(InvalidOverview::NoFrame)?;
    program_of("frame", frame, |symbol| match symbol {
        IrSymbol::Overview(_) => Ok(()),
        IrSymbol::OverviewValue(at) if (*at as usize) < values => Ok(()),
        IrSymbol::OverviewValue(at) => Err(InvalidOverview::NoSuchValue(*at)),
        other => Err(InvalidOverview::NotAnOverviewInput {
            program: "frame",
            symbol: other.clone(),
        }),
    })?;
    inputs_of(&body)?;
    if let Some(drag) = &body.drag {
        drag_of(drag, body.source)?;
    }
    if let Some(wheel) = &body.wheel {
        wheel_of(wheel)?;
    }
    if let Some(path) = &body.background_from_config {
        config_of(path, |kind| kind == ConfigKind::Colour)?;
    }
    if let Some(path) = &body.open_animation_from_config {
        config_of(path, |kind| kind == ConfigKind::Animation)?;
    }
    let open_animation = Some(animation(
        body.open_animation
            .clone()
            .ok_or(InvalidOverview::NoOpenMotion)?,
    )?);
    let drag = body.drag.map(|drag| -> Result<_, InvalidOverview> {
        Ok(OverviewDrag {
            snap_animation: drag.snap_animation.map(animation).transpose()?,
            ..drag
        })
    });
    Ok(OverviewBody {
        open_animation,
        drag: drag.transpose()?,
        mode_values: values_of(body.mode_values)?,
        item_values: values_of(body.item_values)?,
        ..body
    })
}

fn entry_of(entry: &OverviewEntry) -> Result<(), InvalidOverview> {
    match &entry.kind {
        OverviewOpener::Key(key) => name_of("an entry's key", key)?,
        OverviewOpener::Pointer(pointer) => {
            name_of("an entry's modifiers", &pointer.modifiers)?;
            if !ENTRY_BUTTONS.contains(&pointer.button) {
                return Err(InvalidOverview::Button(pointer.button));
            }
        }
    }
    if let Some(action) = &entry.config_action {
        name_of("a config action", action)?;
    }
    Ok(())
}

/// `text` when it is 1 to [`MAX_NAME`] bytes.
fn name_of(what: &'static str, text: &str) -> Result<(), InvalidOverview> {
    if (1..=MAX_NAME).contains(&text.len()) {
        Ok(())
    } else {
        Err(InvalidOverview::Name {
            what,
            bytes: text.len(),
        })
    }
}

/// `path` when it names a config value that `fits`.
fn config_of(path: &str, fits: impl Fn(ConfigKind) -> bool) -> Result<(), InvalidOverview> {
    name_of("a config path", path)?;
    match config_symbols::kind_of(path) {
        None => Err(InvalidOverview::UnknownConfig(path.to_owned())),
        Some(kind) if !fits(kind) => Err(InvalidOverview::ConfigOfAnotherKind(path.to_owned())),
        Some(_) => Ok(()),
    }
}

/// `program` within the caps, its config inputs numbers or bools, its other inputs as `reads`
/// takes them.
fn program_of(
    program: &'static str,
    code: &IrProgram,
    reads: impl Fn(&IrSymbol) -> Result<(), InvalidOverview>,
) -> Result<(), InvalidOverview> {
    if code.code.len() > MAX_PROGRAM_BYTES {
        return Err(InvalidOverview::ProgramTooLong {
            program,
            bytes: code.code.len(),
        });
    }
    if code.inputs.len() > MAX_PROGRAM_INPUTS {
        return Err(InvalidOverview::ProgramInputs {
            program,
            count: code.inputs.len(),
        });
    }
    for symbol in &code.inputs {
        match symbol {
            IrSymbol::Config(path) => config_of(path, |kind| {
                matches!(kind, ConfigKind::Number | ConfigKind::Bool)
            })?,
            other => reads(other)?,
        }
    }
    Ok(())
}

/// Where an action is taken: the place whose rules a send holds.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ActionAt {
    /// An input's, a drop's or another's.
    Input { drop: bool },
    /// A drag's release.
    Release,
}

fn inputs_of(body: &OverviewBody) -> Result<(), InvalidOverview> {
    let inputs = &body.inputs;
    if inputs.len() > MAX_OVERVIEW_INPUTS {
        return Err(InvalidOverview::Inputs(inputs.len()));
    }
    let mut drops = 0;
    for (at, input) in inputs.iter().enumerate() {
        match &input.on {
            OverviewTrigger::Key(key) => name_of("an input's key", key)?,
            OverviewTrigger::Click(node) | OverviewTrigger::Drop(node)
                if *node as usize >= body.nodes.len() =>
            {
                return Err(InvalidOverview::NoSuchNode(*node));
            }
            OverviewTrigger::Drop(place) => {
                drops += 1;
                drop_of(&body.nodes[*place as usize], body, drops)?;
            }
            OverviewTrigger::Click(_) | OverviewTrigger::Release => {}
        }
        let action = input.action.ok_or(InvalidOverview::NoAction(at))?;
        let drop = matches!(input.on, OverviewTrigger::Drop(_));
        if drop && !is_a_drop_s_send(action) {
            return Err(InvalidOverview::Drop(
                "whose action is not send_window { dragged, to_under_pointer }",
            ));
        }
        action_of(action, body.source, ActionAt::Input { drop })?;
    }
    Ok(())
}

/// A drop on `node`, the `nth` of `body`'s, against the rules of the module's table.
fn drop_of(node: &OverviewNode, body: &OverviewBody, nth: usize) -> Result<(), InvalidOverview> {
    if node.view != OverviewView::Group || !node.for_each {
        return Err(InvalidOverview::Drop(
            "on a place that is not a for_each template of a GROUP view",
        ));
    }
    if body.source != OverviewSource::GroupGrid {
        return Err(InvalidOverview::Drop(
            "in a mode of another source than GROUP_GRID",
        ));
    }
    if nth > 1 {
        return Err(InvalidOverview::Drop("a second time in the mode"));
    }
    if body.drag.is_some() {
        return Err(InvalidOverview::Drop("in a mode with a drag"));
    }
    Ok(())
}

/// Whether `action` is the one a drop takes: the lifted window to the item under the pointer.
fn is_a_drop_s_send(action: OverviewAction) -> bool {
    matches!(
        action,
        OverviewAction::SendWindow(OverviewSend {
            window: Some(OverviewSendWindow::Dragged),
            to: Some(OverviewSendTarget::UnderPointer),
            ..
        })
    )
}

fn action_of(
    action: OverviewAction,
    source: OverviewSource,
    at: ActionAt,
) -> Result<(), InvalidOverview> {
    match action {
        OverviewAction::Step(0) | OverviewAction::Number(0) => {
            Err(InvalidOverview::Nowhere(action))
        }
        OverviewAction::SendWindow(send) => send_of(send, source, at),
        _ => Ok(()),
    }
}

/// `send`, taken at `at` in a mode of `source`, against the rules of the module's table.
fn send_of(
    send: OverviewSend,
    source: OverviewSource,
    at: ActionAt,
) -> Result<(), InvalidOverview> {
    let ActionAt::Input { drop } = at else {
        return Err(InvalidOverview::Send("as a drag's release"));
    };
    let window = send
        .window
        .ok_or(InvalidOverview::Send("without its window"))?;
    let to = send.to.ok_or(InvalidOverview::Send("without its group"))?;
    let of_groups = matches!(source, OverviewSource::GroupGrid | OverviewSource::GroupRow);
    match window {
        OverviewSendWindow::Dragged if !drop => {
            return Err(InvalidOverview::Send(
                "of the dragged window outside a drop",
            ));
        }
        OverviewSendWindow::UnderPointer if !of_groups => {
            return Err(InvalidOverview::Send(
                "of the window under the pointer in a mode of no group source",
            ));
        }
        OverviewSendWindow::Chosen if of_groups => {
            return Err(InvalidOverview::Send(
                "of the chosen window in a mode of no window source",
            ));
        }
        _ => {}
    }
    match to {
        OverviewSendTarget::UnderPointer if !of_groups => Err(InvalidOverview::Send(
            "to the group under the pointer in a mode of no group source",
        )),
        OverviewSendTarget::Chosen if !of_groups => Err(InvalidOverview::Send(
            "to the chosen group in a mode of no group source",
        )),
        OverviewSendTarget::Number(n) if !(1..=MAX_ITEMS as u32).contains(&n) => {
            Err(InvalidOverview::Send("to a number outside 1..=64"))
        }
        _ => Ok(()),
    }
}

fn finite(what: &'static str, values: &[f32]) -> Result<(), InvalidOverview> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(InvalidOverview::NotFinite(what))
    }
}

fn drag_of(drag: &OverviewDrag, source: OverviewSource) -> Result<(), InvalidOverview> {
    finite("the drag's scale", &[drag.scale_x])?;
    finite("the drag's scale", drag.scale_y.as_slice())?;
    let axis = "the drag's second axis";
    finite(axis, drag.min_y.as_slice())?;
    finite(axis, drag.max_y.as_slice())?;
    if let (Some(min), Some(max)) = (drag.min_y, drag.max_y)
        && min > max
    {
        return Err(InvalidOverview::Reversed(axis));
    }
    for path in [&drag.scale_x_from_config, &drag.scale_y_from_config]
        .into_iter()
        .flatten()
    {
        config_of(path, |kind| kind == ConfigKind::Number)?;
    }
    match drag.snap_to {
        None => {}
        Some(OverviewSnap::Multiple(of)) => {
            finite("the drag's snap", &[of])?;
            if of <= 0.0 {
                return Err(InvalidOverview::NotAbove0("the drag's snap"));
            }
        }
        Some(OverviewSnap::Pages(pages)) => {
            if !pages.period.is_finite() {
                return Err(InvalidOverview::NotFinite("the paging's period"));
            }
            if pages.period <= 0.0 {
                return Err(InvalidOverview::NotAbove0("the paging's period"));
            }
        }
    }
    if drag.snap_to.is_some() && drag.snap_animation.is_none() {
        return Err(InvalidOverview::NoSnapMotion);
    }
    if let Some(path) = &drag.snap_animation_from_config {
        config_of(path, |kind| kind == ConfigKind::Animation)?;
    }
    if let Some(action) = drag.on_release {
        action_of(action, source, ActionAt::Release)?;
    }
    Ok(())
}

fn wheel_of(wheel: &OverviewWheel) -> Result<(), InvalidOverview> {
    finite("the wheel", &[wheel.step, wheel.min, wheel.max])?;
    if wheel.min > wheel.max {
        return Err(InvalidOverview::Reversed("the wheel"));
    }
    if let Some(path) = &wheel.step_from_config {
        config_of(path, |kind| kind == ConfigKind::Number)?;
    }
    Ok(())
}

fn animation(animation: UiAnimation) -> Result<UiAnimation, InvalidOverview> {
    animation_of(animation).map_err(InvalidOverview::Animation)
}

fn values_of(values: Vec<OverviewValue>) -> Result<Vec<OverviewValue>, InvalidOverview> {
    values
        .into_iter()
        .map(|value| {
            let target = value
                .target
                .as_ref()
                .ok_or(InvalidOverview::IncompleteValue("target"))?;
            program_of("target", target, |symbol| match symbol {
                IrSymbol::Overview(_) => Ok(()),
                other => Err(InvalidOverview::NotAnOverviewInput {
                    program: "target",
                    symbol: other.clone(),
                }),
            })?;
            let motion = value
                .animation
                .clone()
                .ok_or(InvalidOverview::IncompleteValue("animation"))?;
            Ok(OverviewValue {
                animation: Some(animation(motion)?),
                ..value
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
