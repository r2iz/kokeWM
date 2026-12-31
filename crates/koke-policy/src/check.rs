// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokeWM accepts from a policy (m2-plan 3.9, 3.13; ADR-022 decision 17): every command
//! and every manage reply is checked against a world (the one kokeWM shows when it applies
//! them) first.
//!
//! | What | Refused when | Changed |
//! |---|---|---|
//! | a command on a window | the window is not in the world (not mapped, or gone) | |
//! | `Place` | as above; its rectangle is not finite, or not wider and taller than 0 | its size is at most [`MAX_EXTENT`]; it is moved to keep [`REACH`] on an output |
//! | a manage reply | its position or size is not finite, or the size not above 0 | as `Place`; without a size, it keeps [`REACH`] × [`REACH`] at its corner on an output |
//! | `WarpCursor` | either coordinate is not finite | the compositor clamps to the desktop when applying the batch |
//! | `SetTiled` | as a command on a window | |
//! | `Spawn` | no program, an empty program, or a NUL byte in an argument | |
//! | `SetBindings` | a binding without keys, or two bindings of the same keys | |
//! | `SetTag` | as a command on a window; a tag over [`MAX_TAG`] bytes | |
//! | `SetGroup` | as a command on a window; a group the world does not declare | |
//! | `ActivateGroup` | an output or a group the world does not have; a group for another monitor | |
//! | a transition (`Place`, `SetState`, `SetMinimized`, `ActivateGroup`, `ManageReply.open`) | — | refused alone ([`transition::check`]): the command goes on without it |
//! | a manage reply's group | — | one the world does not declare is left out |
//! | a declaration (`SetAnimationRules`, `DeclareSnapZones`, `DeclareGroups`) | — | its items are checked one by one: a refused one is left out (or, a refused transition, taken as not specified), and kokeWM tells the policy ([`Checked::refused`]) |
//!
//! The items of a declaration:
//!
//! | Item | Refused when | Changed |
//! |---|---|---|
//! | any | past the [`MAX_RULES`], [`MAX_ZONES`] or [`MAX_GROUPS`] first | |
//! | an animation rule | its app id is over [`MAX_NAME`] bytes | a refused spec is not specified |
//! | a snap zone | an id an earlier one has; a depth, a corner or a rectangle not finite; a rectangle with no width or height | its depth and corner are clamped to [`MAX_DEPTH`] and [`MAX_CORNER`], its rectangle to the usable area; a refused transition is not specified |
//! | a group | an id an earlier one has, or its cell for the same monitor; a name, or a part of its monitor's identity, over [`MAX_NAME`] bytes; a cell past [`GRID_CELLS`] | |
//!
//! "On an output": the outputs that are powered, or every output while none is; without
//! outputs, positions are not changed. A window keeps `REACH` × `REACH` logical pixels on
//! one of them (all of a smaller window), so that the user can always reach it. A virtual output
//! counts for the window on it alone: another one placed there goes inside the nearest monitor
//! (ADR-051 decision 13).

mod declarations;

use crate::contract::{
    AnimationSpec, BindingDecl, Command, DeclarationKind, DeclarationRefusal, Effect, GridCell,
    GroupDecl, GroupId, ManageReply, OutputInfo, PolicyOutputId, PolicyWindowId, Rect,
    RefusedDeclaration, Size, WindowInfo, World,
};
use crate::groups;
use crate::transition::{self, Kind};

/// How much of a window (logical pixels across and down) stays on an output.
pub const REACH: f64 = 32.0;

/// The largest width or height a policy may give a window, in logical pixels.
pub const MAX_EXTENT: f64 = 16384.0;

/// The longest tag a policy may give a window, in bytes (of UTF-8).
pub const MAX_TAG: usize = 256;

/// The longest app id of a rule's match, name of a group, or part of the identity of a group's
/// monitor, in bytes (of UTF-8).
pub const MAX_NAME: usize = MAX_TAG;

/// The most animation rules a policy may declare.
pub const MAX_RULES: usize = 256;

/// The most snap zones a policy may declare.
pub const MAX_ZONES: usize = 64;

/// The most groups a policy may declare.
pub const MAX_GROUPS: usize = 256;

/// How many columns, and rows, the grid of groups has.
pub const GRID_CELLS: u32 = 64;

/// The deepest band of a snap zone, in logical pixels.
pub const MAX_DEPTH: f64 = 1000.0;

/// The longest corner of a snap zone, in logical pixels.
pub const MAX_CORNER: f64 = 4000.0;

/// The longest title kokeWM tells a policy, in bytes (of UTF-8; ADR-022 decision 17).
pub const MAX_TITLE: usize = 512;

/// The longest app id kokeWM tells a policy, in bytes (of UTF-8).
pub const MAX_APP_ID: usize = 255;

/// The longest tag of a client's toplevel kokeWM tells a policy, in bytes (of UTF-8).
pub const MAX_TOPLEVEL_TAG: usize = 128;

/// The longest description of a client's toplevel kokeWM tells a policy, in bytes (of UTF-8).
pub const MAX_TOPLEVEL_DESCRIPTION: usize = 256;

/// `text`, cut at a character's boundary to at most `max` bytes.
pub fn clipped(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let end = (0..=max)
        .rev()
        .find(|&at| text.is_char_boundary(at))
        .unwrap_or(0);
    &text[..end]
}

/// Something kokeWM accepted from a policy, after the changes [`check`](self) makes, and the
/// parts of it it refused.
#[derive(Clone, Debug, PartialEq)]
pub struct Checked<T> {
    value: T,
    refused: Vec<RefusedPart>,
}

impl<T> Checked<T> {
    /// What was accepted.
    pub fn get(&self) -> &T {
        &self.value
    }

    /// What was accepted, to apply.
    pub fn into_inner(self) -> T {
        self.value
    }

    /// The parts kokeWM refused while it accepted the rest.
    pub fn refused(&self) -> &[RefusedPart] {
        &self.refused
    }
}

/// A part of a command or a reply kokeWM refused while it took the rest.
#[derive(Clone, Debug, PartialEq)]
pub struct RefusedPart {
    /// The item of a declaration it is, which kokeWM tells the policy of
    /// ([`Event::DeclarationsRefused`](crate::contract::Event::DeclarationsRefused)); `None`:
    /// a transition or a group of a command or a reply, which kokeWM only logs.
    pub item: Option<(DeclarationKind, u32)>,
    /// Why.
    pub why: Rejected,
}

/// The items of declarations among `parts`, as kokeWM tells the policy of them.
pub fn declarations_refused<'a>(
    parts: impl IntoIterator<Item = &'a RefusedPart>,
) -> Vec<RefusedDeclaration> {
    parts
        .into_iter()
        .filter_map(|part| {
            let (kind, index) = part.item?;
            Some(RefusedDeclaration {
                kind,
                index,
                detail: part.why.to_string(),
                reason: Some(DeclarationRefusal::Invalid),
                image: Vec::new(),
                slot: None,
                declared_id: None,
                shader: Vec::new(),
            })
        })
        .collect()
}

/// Why a command, a reply or a part of one was refused.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum Rejected {
    /// The window is not in the world the policy decided from.
    #[error("no mapped window {0:?}")]
    UnknownWindow(PolicyWindowId),
    /// A position or a size is NaN or infinite.
    #[error("a position or size is not finite")]
    NotFinite,
    /// A width or a height is 0 or less.
    #[error("a width or height is not above 0")]
    EmptySize,
    /// `Spawn` names no program.
    #[error("no program to start")]
    NoProgram,
    /// An argument of `Spawn` holds a NUL byte, which no program can be given.
    #[error("an argument holds a NUL byte")]
    NulInArgument,
    /// A binding has no keys.
    #[error("a binding has no keys")]
    NoKeys,
    /// Two bindings have the same keys.
    #[error("two bindings of {0:?}")]
    DuplicateBinding(String),
    /// A tag is longer than [`MAX_TAG`] bytes: this many.
    #[error("a tag of {0} bytes, over {MAX_TAG}")]
    TagTooLong(usize),
    /// The command is of a later version of the contract than the session's.
    #[error("a command of version {needs}, in a session of version {chosen}")]
    NotInVersion {
        /// The version that has it.
        needs: u32,
        /// The session's.
        chosen: u32,
    },
    /// The output is not in the world.
    #[error("no output {0:?}")]
    UnknownOutput(PolicyOutputId),
    /// The group is not declared.
    #[error("no declared group {0:?}")]
    UnknownGroup(GroupId),
    /// The group is another monitor's.
    #[error("group {group:?} is not for output {output:?}")]
    GroupNotForOutput {
        /// The group.
        group: GroupId,
        /// The output.
        output: PolicyOutputId,
    },
    /// An item past the most a declaration may have.
    #[error("past the {0} items a declaration may have")]
    TooMany(usize),
    /// A text is longer than its cap.
    #[error("a text of {bytes} bytes, over {max}")]
    TooLong {
        /// Its length.
        bytes: usize,
        /// The cap.
        max: usize,
    },
    /// An id an earlier item of the declaration has.
    #[error("the id of an earlier item")]
    DuplicateId,
    /// Two groups of the same monitor in one cell.
    #[error("cell {0:?} holds an earlier group of the same monitor")]
    DuplicateCell(GridCell),
    /// A cell off the grid.
    #[error("cell {0:?} is off the grid of {GRID_CELLS} by {GRID_CELLS}")]
    OffGrid(GridCell),
    /// A curve kokeWM cannot follow.
    #[error("a curve kokeWM cannot follow: {0}")]
    BadCurve(&'static str),
    /// Parameters of another effect.
    #[error("parameters of another effect than {0:?}")]
    ParamsOfAnotherEffect(Effect),
    /// An effect that does not animate that kind of change.
    #[error("{effect:?} does not animate {kind:?}")]
    EffectNotFor {
        /// The effect.
        effect: Effect,
        /// The kind of change.
        kind: Kind,
    },
    /// A zoom from a scale of 0 or less.
    #[error("a zoom from a scale not above 0")]
    ScaleNotPositive,
    /// A width or a height below 0.
    #[error("a width or height below 0")]
    NegativeSize,
}

/// Checks that `command` is of the contract's version `chosen` (or an earlier one).
pub fn version(command: &Command, chosen: u32) -> Result<(), Rejected> {
    let needs = command.version();
    if needs <= chosen {
        Ok(())
    } else {
        Err(Rejected::NotInVersion { needs, chosen })
    }
}

/// Checks `command` against `world`.
pub fn command(command: Command, world: &World) -> Result<Checked<Command>, Rejected> {
    let mut refused = Vec::new();
    let checked = match command {
        Command::Place {
            id,
            rect,
            transition,
        } => {
            let now = known(id, world)?.output;
            let size = size(rect.width, rect.height)?;
            let (x, y) = reachable(rect.x, rect.y, size, now, world)?;
            Command::Place {
                id,
                rect: Rect {
                    x,
                    y,
                    width: size.width,
                    height: size.height,
                },
                transition: transition_of(transition, Kind::Resize, &mut refused),
            }
        }
        Command::SetState {
            id,
            state,
            transition,
        } => {
            known(id, world)?;
            Command::SetState {
                id,
                state,
                transition: transition_of(transition, Kind::Resize, &mut refused),
            }
        }
        Command::SetMinimized {
            id,
            minimized,
            transition,
        } => {
            known(id, world)?;
            Command::SetMinimized {
                id,
                minimized,
                transition: transition_of(transition, Kind::Minimize, &mut refused),
            }
        }
        Command::Focus { id }
        | Command::Raise { id }
        | Command::Lower { id }
        | Command::SetVisible { id, .. }
        | Command::Close { id }
        | Command::CancelInteractive { id }
        | Command::SetTiled { id, .. } => {
            known(id, world)?;
            command
        }
        Command::Spawn { ref argv } => {
            match argv.first() {
                Some(program) if !program.is_empty() => {}
                _ => return Err(Rejected::NoProgram),
            }
            if argv.iter().any(|arg| arg.contains('\0')) {
                return Err(Rejected::NulInArgument);
            }
            command
        }
        Command::SetBindings(ref decls) => {
            distinct_keys(decls)?;
            command
        }
        Command::SetTag { id, ref tag } => {
            known(id, world)?;
            if tag.len() > MAX_TAG {
                return Err(Rejected::TagTooLong(tag.len()));
            }
            command
        }
        Command::ResetDeclarations => command,
        // Checked with the batch's other UI commands, or cursors, after it (m6-plan 3.46;
        // crate::ui, crate::cursor).
        Command::UiDeclare(_) | Command::UiPatch(_) | Command::DeclareCursor(_) => command,
        // Its shape is checked, and it is kept for the app, with the batch's other effects
        // (crate::effect).
        Command::DeclareEffect(_) => command,
        // Their shapes are checked, and they are kept for the app, with the batch's other
        // simulation changes (crate::simulation).
        Command::DeclareSimulation(_) | Command::SetSimulationRules(_) => command,
        // Its shape is checked, and it is kept for the app, with the batch's other overview
        // changes (crate::overview).
        Command::DeclareOverview(_) => command,
        // Checked with the batch's other overlays, after it (crate::overlay).
        Command::ShowOverlay(_) => command,
        // The app matches it to an open mode's Custom action (or drops it).
        Command::Overview(_) => command,
        Command::WarpCursor(at) => {
            if !at.x.is_finite() || !at.y.is_finite() {
                return Err(Rejected::NotFinite);
            }
            command
        }
        Command::SetAnimationRules(rules) => {
            Command::SetAnimationRules(declarations::rules(rules, &mut refused))
        }
        Command::DeclareSnapZones(zones) => {
            Command::DeclareSnapZones(declarations::snap_zones(zones, &mut refused))
        }
        Command::DeclareGroups(decls) => {
            Command::DeclareGroups(declarations::groups(decls, &mut refused))
        }
        Command::SetGroup { id, group } => {
            known(id, world)?;
            if let Some(group) = group {
                declared(group, world)?;
            }
            command
        }
        Command::ActivateGroup {
            output,
            group,
            transition,
        } => {
            let on = world
                .outputs
                .iter()
                .find(|o| o.id == output)
                .ok_or(Rejected::UnknownOutput(output))?;
            if !groups::is_for(declared(group, world)?, on) {
                return Err(Rejected::GroupNotForOutput { group, output });
            }
            Command::ActivateGroup {
                output,
                group,
                transition: transition_of(transition, Kind::GroupSwitch, &mut refused),
            }
        }
    };
    Ok(Checked {
        value: checked,
        refused,
    })
}

/// Checks `reply`, for a window that is not mapped yet, against `world`; `beside` is the output
/// of the window it is a dialog of, where it goes if the reply is on that one.
pub fn manage(
    reply: ManageReply,
    beside: Option<PolicyOutputId>,
    world: &World,
) -> Result<Checked<ManageReply>, Rejected> {
    let size = reply.size.map(|s| size(s.width, s.height)).transpose()?;
    let corner = size.unwrap_or(Size {
        width: REACH,
        height: REACH,
    });
    let (x, y) = reachable(reply.x, reply.y, corner, beside, world)?;
    let mut refused = Vec::new();
    let open = transition_of(reply.open, Kind::Open, &mut refused);
    let group = reply.group.filter(|&group| match declared(group, world) {
        Ok(_) => true,
        Err(why) => {
            refused.push(RefusedPart { item: None, why });
            false
        }
    });
    Ok(Checked {
        value: ManageReply {
            x,
            y,
            size,
            open,
            group,
            ..reply
        },
        refused,
    })
}

/// `transition` checked for a change of `kind`; a refused one is not specified, and noted.
fn transition_of(
    spec: Option<AnimationSpec>,
    kind: Kind,
    refused: &mut Vec<RefusedPart>,
) -> Option<AnimationSpec> {
    match transition::check(spec?, kind) {
        Ok(checked) => checked,
        Err(why) => {
            refused.push(RefusedPart { item: None, why });
            None
        }
    }
}

fn known(id: PolicyWindowId, world: &World) -> Result<&WindowInfo, Rejected> {
    (world.windows.iter())
        .find(|w| w.id == id)
        .ok_or(Rejected::UnknownWindow(id))
}

fn declared(group: GroupId, world: &World) -> Result<&GroupDecl, Rejected> {
    world
        .groups
        .iter()
        .find(|g| g.id == group)
        .ok_or(Rejected::UnknownGroup(group))
}

/// A finite size above 0, at most [`MAX_EXTENT`] each way.
fn size(width: f64, height: f64) -> Result<Size, Rejected> {
    if !width.is_finite() || !height.is_finite() {
        return Err(Rejected::NotFinite);
    }
    if width <= 0.0 || height <= 0.0 {
        return Err(Rejected::EmptySize);
    }
    Ok(Size {
        width: width.min(MAX_EXTENT),
        height: height.min(MAX_EXTENT),
    })
}

/// Where a window of `size` on output `now` goes at (`x`, `y`) to keep [`REACH`] on an output:
/// where that is if it does, else as near as it gets to the output it overlaps most (or the
/// nearest one), of those [in reach](groups::in_reach). One that lies on an output out of reach
/// goes inside instead: its place there says nothing of how much of it is to be seen here.
fn reachable(
    x: f64,
    y: f64,
    size: Size,
    now: Option<PolicyOutputId>,
    world: &World,
) -> Result<(f64, f64), Rejected> {
    if !x.is_finite() || !y.is_finite() {
        return Err(Rejected::NotFinite);
    }
    let window = Rect {
        x,
        y,
        width: size.width,
        height: size.height,
    };
    let outputs = groups::in_reach(&window, now, &world.outputs);
    let lies_on = |o: &OutputInfo| overlap_area(&window, &o.rect) > 0.0;
    let astray = (world.outputs.iter()).any(|o| lies_on(o) && !outputs.contains(&o));
    let powered: Vec<&OutputInfo> = (outputs.iter()).copied().filter(|o| o.powered).collect();
    let outputs = if powered.is_empty() { outputs } else { powered };
    let reach = (size.width.min(REACH), size.height.min(REACH));
    if outputs.iter().any(|o| keeps(&window, &o.rect, reach)) {
        return Ok((x, y));
    }
    let nearest = outputs.into_iter().min_by(|a, b| {
        let key = |o: &OutputInfo| (-overlap_area(&window, &o.rect), distance(&window, &o.rect));
        key(a)
            .partial_cmp(&key(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(match nearest {
        None => (x, y),
        Some(o) if astray => (
            inside_axis(x, size.width, o.usable.x, o.usable.width),
            inside_axis(y, size.height, o.usable.y, o.usable.height),
        ),
        Some(o) => (
            clamp_axis(x, size.width, reach.0, o.rect.x, o.rect.width),
            clamp_axis(y, size.height, reach.1, o.rect.y, o.rect.height),
        ),
    })
}

/// The length of the overlap of `[a, a + a_len)` and `[b, b + b_len)`.
fn overlap(a: f64, a_len: f64, b: f64, b_len: f64) -> f64 {
    ((a + a_len).min(b + b_len) - a.max(b)).max(0.0)
}

fn keeps(window: &Rect, area: &Rect, reach: (f64, f64)) -> bool {
    overlap(window.x, window.width, area.x, area.width) >= reach.0
        && overlap(window.y, window.height, area.y, area.height) >= reach.1
}

fn overlap_area(window: &Rect, area: &Rect) -> f64 {
    overlap(window.x, window.width, area.x, area.width)
        * overlap(window.y, window.height, area.y, area.height)
}

/// How far the centre of `window` is from `area`.
fn distance(window: &Rect, area: &Rect) -> f64 {
    let gap = |c: f64, start: f64, len: f64| (start - c).max(c - (start + len)).max(0.0);
    let (cx, cy) = (
        window.x + window.width / 2.0,
        window.y + window.height / 2.0,
    );
    gap(cx, area.x, area.width).hypot(gap(cy, area.y, area.height))
}

/// `start` moved as little as it takes for `[start, start + len)` to lie in
/// `[area, area + area_len)`, or `area` if it is longer.
fn inside_axis(start: f64, len: f64, area: f64, area_len: f64) -> f64 {
    start.min(area + area_len - len).max(area)
}

/// `start` moved as little as it takes for `[start, start + len)` to overlap
/// `[area, area + area_len)` by `reach`.
fn clamp_axis(start: f64, len: f64, reach: f64, area: f64, area_len: f64) -> f64 {
    let low = area - len + reach;
    let high = area + area_len - reach;
    if low > high {
        area
    } else {
        start.clamp(low, high)
    }
}

/// No two of `decls` have the same keys, and each has some.
fn distinct_keys(decls: &[BindingDecl]) -> Result<(), Rejected> {
    let mut seen = std::collections::BTreeSet::new();
    for decl in decls {
        let keys = decl.spec.trim();
        if keys.is_empty() {
            return Err(Rejected::NoKeys);
        }
        if !seen.insert(keys) {
            return Err(Rejected::DuplicateBinding(keys.to_owned()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{Checked, MAX_EXTENT, MAX_TAG, REACH, Rejected, command, manage};
    use crate::contract::{
        BindingAction, BindingDecl, BindingFlags, CallbackId, Command, DecorationMode,
        HeadIdentity, ManageReply, OutputInfo, OwnerKind, Point, PolicyOutputId, PolicyWindowId,
        Rect, Size, TiledEdges, WindowAction, WindowInfo, WindowState, World,
    };

    const KNOWN: PolicyWindowId = PolicyWindowId {
        index: 1,
        generation: 0,
    };
    const UNKNOWN: PolicyWindowId = PolicyWindowId {
        index: 1,
        generation: 1,
    };

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn output(id: u32, at: Rect, powered: bool) -> OutputInfo {
        OutputInfo {
            id: PolicyOutputId(id),
            identity: HeadIdentity {
                make: String::new(),
                model: String::new(),
                serial: String::new(),
                connector: format!("OUT-{id}"),
            },
            rect: at,
            usable: at,
            scale: 1.0,
            powered,
            active_group: None,
        }
    }

    fn window(id: PolicyWindowId, at: Rect) -> WindowInfo {
        WindowInfo {
            id,
            app_id: String::new(),
            title: String::new(),
            rect: at,
            output: None,
            state: WindowState::Normal,
            minimized: false,
            hidden_by_policy: false,
            parent: None,
            home: None,
            tag: String::new(),
            group: None,
            modal: false,
            toplevel_tag: String::new(),
            toplevel_description: String::new(),
        }
    }

    /// Two outputs side by side, 1920x1080 and 1280x1024, and one window on the first.
    fn world() -> World {
        world_with(vec![
            output(0, rect(0.0, 0.0, 1920.0, 1080.0), true),
            output(1, rect(1920.0, 0.0, 1280.0, 1024.0), true),
        ])
    }

    fn world_with(outputs: Vec<OutputInfo>) -> World {
        World {
            serial: 1,
            outputs,
            windows: vec![window(KNOWN, rect(10.0, 10.0, 200.0, 100.0))],
            stack: vec![KNOWN],
            window_focus: Some(KNOWN),
            keyboard_owner_kind: OwnerKind::Window,
            pointer: Some(Point { x: 0.0, y: 0.0 }),
            groups: Vec::new(),
        }
    }

    fn place(at: Rect) -> Command {
        Command::Place {
            id: KNOWN,
            rect: at,
            transition: None,
        }
    }

    /// Where a checked `Place` puts the window.
    fn placed(at: Rect, world: &World) -> Result<Rect, Rejected> {
        match command(place(at), world)?.into_inner() {
            Command::Place { rect, .. } => Ok(rect),
            other => panic!("a place stays a place: {other:?}"),
        }
    }

    fn reply(x: f64, y: f64, size: Option<Size>) -> ManageReply {
        ManageReply {
            x,
            y,
            size,
            state: WindowState::Normal,
            focus: true,
            decoration: DecorationMode::Client,
            open: None,
            group: None,
            tiled: TiledEdges::NONE,
        }
    }

    #[test]
    fn set_tiled_requires_stage_six() {
        let set = Command::SetTiled {
            id: KNOWN,
            edges: TiledEdges::ALL,
        };
        assert_eq!(set.name(), "SetTiled");
        assert_eq!(
            super::version(&set, 5),
            Err(Rejected::NotInVersion {
                needs: 6,
                chosen: 5
            })
        );
        assert_eq!(super::version(&set, 6), Ok(()));
    }

    #[test]
    fn warp_cursor_requires_stage_six_and_finite_global_coordinates() {
        let warp = |x, y| Command::WarpCursor(crate::contract::Point { x, y });
        let valid = warp(-123.25, 45.5);
        assert_eq!(valid.name(), "WarpCursor");
        assert_eq!(
            super::version(&valid, 5),
            Err(Rejected::NotInVersion {
                needs: 6,
                chosen: 5
            })
        );
        assert_eq!(super::version(&valid, 6), Ok(()));
        assert_eq!(
            command(valid.clone(), &world()).unwrap().into_inner(),
            valid
        );
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for c in [warp(bad, 0.0), warp(0.0, bad)] {
                assert_eq!(command(c, &world()), Err(Rejected::NotFinite));
            }
        }
    }

    /// Every command that names a window is refused for a window the world does not have,
    /// and passes unchanged for one it has.
    #[test]
    fn commands_on_windows_need_a_mapped_window() {
        let on = |id: PolicyWindowId| {
            [
                Command::Focus { id },
                Command::Raise { id },
                Command::Lower { id },
                Command::SetVisible { id, visible: false },
                Command::SetState {
                    id,
                    state: WindowState::Fullscreen,
                    transition: None,
                },
                Command::SetMinimized {
                    id,
                    minimized: true,
                    transition: None,
                },
                Command::Close { id },
                Command::CancelInteractive { id },
                Command::SetTag {
                    id,
                    tag: "ws=1,2".into(),
                },
                Command::Place {
                    id,
                    rect: rect(10.0, 10.0, 50.0, 50.0),
                    transition: None,
                },
                Command::SetTiled {
                    id,
                    edges: TiledEdges {
                        left: true,
                        ..TiledEdges::NONE
                    },
                },
            ]
        };
        for c in on(UNKNOWN) {
            assert_eq!(
                command(c.clone(), &world()),
                Err(Rejected::UnknownWindow(UNKNOWN)),
                "{c:?}"
            );
        }
        for c in on(KNOWN) {
            assert_eq!(
                command(c.clone(), &world()).map(|c| c.into_inner()),
                Ok(c.clone()),
                "{c:?}"
            );
        }
    }

    #[test]
    fn a_place_that_is_not_finite_or_empty_is_refused() {
        let w = world();
        assert_eq!(
            placed(rect(f64::NAN, 0.0, 10.0, 10.0), &w),
            Err(Rejected::NotFinite)
        );
        assert_eq!(
            placed(rect(0.0, 0.0, f64::INFINITY, 10.0), &w),
            Err(Rejected::NotFinite)
        );
        assert_eq!(
            placed(rect(0.0, 0.0, 0.0, 10.0), &w),
            Err(Rejected::EmptySize)
        );
        assert_eq!(
            placed(rect(0.0, 0.0, 10.0, -1.0), &w),
            Err(Rejected::EmptySize)
        );
    }

    /// The table of where a `Place` ends up.
    #[test]
    fn a_place_keeps_a_corner_of_the_window_on_an_output() {
        let w = world();
        let cases = [
            // On the first output: unchanged.
            (
                rect(100.0, 200.0, 300.0, 200.0),
                rect(100.0, 200.0, 300.0, 200.0),
            ),
            // Across both outputs: unchanged.
            (
                rect(1800.0, 0.0, 300.0, 200.0),
                rect(1800.0, 0.0, 300.0, 200.0),
            ),
            // Hanging off the top left, but 32 x 32 on the output: unchanged.
            (
                rect(-268.0, -168.0, 300.0, 200.0),
                rect(-268.0, -168.0, 300.0, 200.0),
            ),
            // Further off the top left: back to 32 x 32 on it.
            (
                rect(-1000.0, -1000.0, 300.0, 200.0),
                rect(-268.0, -168.0, 300.0, 200.0),
            ),
            // Off the right of the second output: 32 on it.
            (
                rect(5000.0, 500.0, 300.0, 200.0),
                rect(3168.0, 500.0, 300.0, 200.0),
            ),
            // Below the second output (which ends at 1024): 32 on it.
            (
                rect(2000.0, 1060.0, 300.0, 200.0),
                rect(2000.0, 992.0, 300.0, 200.0),
            ),
            // A window smaller than 32 stays wholly on it.
            (rect(-50.0, 10.0, 20.0, 20.0), rect(0.0, 10.0, 20.0, 20.0)),
            // The size is at most MAX_EXTENT.
            (
                rect(0.0, 0.0, 1.0e9, 100.0),
                rect(0.0, 0.0, MAX_EXTENT, 100.0),
            ),
        ];
        for (asked, expected) in cases {
            assert_eq!(placed(asked, &w), Ok(expected), "{asked:?}");
        }
    }

    /// A powered-off output shows nothing: windows are kept on the powered ones. Without a
    /// powered output, on any; without outputs, where the policy put them.
    #[test]
    fn a_place_keeps_windows_on_powered_outputs() {
        let off_left = world_with(vec![
            output(0, rect(0.0, 0.0, 1920.0, 1080.0), false),
            output(1, rect(1920.0, 0.0, 1280.0, 1024.0), true),
        ]);
        assert_eq!(
            placed(rect(100.0, 100.0, 300.0, 200.0), &off_left),
            Ok(rect(1920.0 - 300.0 + REACH, 100.0, 300.0, 200.0))
        );
        let all_off = world_with(vec![output(0, rect(0.0, 0.0, 1920.0, 1080.0), false)]);
        assert_eq!(
            placed(rect(-1000.0, 100.0, 300.0, 200.0), &all_off),
            Ok(rect(-268.0, 100.0, 300.0, 200.0))
        );
        let none = world_with(Vec::new());
        assert_eq!(
            placed(rect(-1000.0, 1.0e6, 300.0, 200.0), &none),
            Ok(rect(-1000.0, 1.0e6, 300.0, 200.0))
        );
    }

    #[test]
    fn a_spawn_needs_a_program() {
        let spawn = |argv: &[&str]| Command::Spawn {
            argv: argv.iter().map(|a| (*a).to_owned()).collect(),
        };
        let w = world();
        assert_eq!(command(spawn(&[]), &w), Err(Rejected::NoProgram));
        assert_eq!(command(spawn(&["", "-a"]), &w), Err(Rejected::NoProgram));
        assert_eq!(
            command(spawn(&["foot", "a\0b"]), &w),
            Err(Rejected::NulInArgument)
        );
        assert_eq!(
            command(spawn(&["foot", ""]), &w).map(Checked::into_inner),
            Ok(spawn(&["foot", ""])),
            "an empty argument is an argument"
        );
    }

    #[test]
    fn bindings_need_keys_and_differ() {
        let decl = |spec: &str| BindingDecl {
            spec: spec.into(),
            action: BindingAction::Callback(CallbackId(1)),
            flags: BindingFlags::default(),
        };
        let close = BindingDecl {
            spec: "Mod+Q".into(),
            action: BindingAction::Focused(WindowAction::Close),
            flags: BindingFlags {
                repeat: true,
                when_locked: true,
                when_inhibited: true,
            },
        };
        let w = world();
        let set = |decls: Vec<BindingDecl>| command(Command::SetBindings(decls), &w);
        assert_eq!(set(vec![decl(" ")]), Err(Rejected::NoKeys));
        assert_eq!(
            set(vec![decl("Alt+Tab"), close.clone(), decl("Alt+Tab")]),
            Err(Rejected::DuplicateBinding("Alt+Tab".into()))
        );
        let fine = vec![decl("Alt+Tab"), decl("Alt+Shift+Tab"), close];
        assert_eq!(
            set(fine.clone()).map(Checked::into_inner),
            Ok(Command::SetBindings(fine))
        );
        assert_eq!(
            set(Vec::new()).map(Checked::into_inner),
            Ok(Command::SetBindings(Vec::new())),
            "a policy may take every binding back"
        );
    }

    /// A tag is the policy's own: any text up to MAX_TAG bytes (empty takes it off), on a
    /// window of the world.
    #[test]
    fn a_tag_is_at_most_max_tag_bytes() {
        let w = world();
        let tag = |tag: String| command(Command::SetTag { id: KNOWN, tag }, &w);
        let longest = "é".repeat(MAX_TAG / 2);
        assert_eq!(
            tag(longest.clone()).map(Checked::into_inner),
            Ok(Command::SetTag {
                id: KNOWN,
                tag: longest.clone(),
            })
        );
        assert_eq!(
            tag(String::new()).map(Checked::into_inner),
            Ok(Command::SetTag {
                id: KNOWN,
                tag: String::new(),
            })
        );
        assert_eq!(
            tag(format!("{longest}x")),
            Err(Rejected::TagTooLong(MAX_TAG + 1))
        );
    }

    #[test]
    fn a_manage_reply_keeps_the_new_window_reachable() {
        let w = world();
        let checked = |r: ManageReply| manage(r, None, &w).map(Checked::into_inner);
        assert_eq!(
            checked(reply(f64::NAN, 0.0, None)),
            Err(Rejected::NotFinite)
        );
        let empty = Some(Size {
            width: 0.0,
            height: 10.0,
        });
        assert_eq!(checked(reply(0.0, 0.0, empty)), Err(Rejected::EmptySize));
        assert_eq!(
            checked(reply(100.0, 100.0, None)),
            Ok(reply(100.0, 100.0, None))
        );
        assert_eq!(
            checked(reply(5000.0, -500.0, None)),
            Ok(reply(3200.0 - REACH, 0.0, None)),
            "without a size, its corner stays on an output"
        );
        let big = Some(Size {
            width: 1.0e9,
            height: 400.0,
        });
        let clamped = Some(Size {
            width: MAX_EXTENT,
            height: 400.0,
        });
        assert_eq!(
            checked(reply(-1.0e9, 10.0, big)),
            Ok(reply(REACH - MAX_EXTENT, 10.0, clamped))
        );
    }

    /// A place over a virtual output goes into the nearest monitor instead, whole, but for a
    /// window that is on it: that one goes on it as on any output (ADR-051). A dialog goes
    /// beside its window.
    #[test]
    fn a_place_reaches_no_virtual_output_the_window_is_not_on() {
        let shared = OutputInfo {
            identity: HeadIdentity {
                make: "kokeWM".into(),
                model: "Virtual".into(),
                serial: String::new(),
                connector: "VIRTUAL-1".into(),
            },
            ..output(7, rect(8000.0, 0.0, 1920.0, 1080.0), true)
        };
        let made = shared.id;
        let mut w = world_with(vec![
            output(0, rect(0.0, 0.0, 1920.0, 1080.0), true),
            shared,
        ]);
        let over = rect(8100.0, 100.0, 200.0, 100.0);
        let near = rect(1720.0, 100.0, 200.0, 100.0);
        assert_eq!(placed(over, &w), Ok(near));
        assert_eq!(placed(near, &w), Ok(near), "and stays there");
        let larger = |x, y| rect(x, y, 2000.0, 1200.0);
        assert_eq!(placed(larger(8100.0, 100.0), &w), Ok(larger(0.0, 0.0)));
        let reaching = rect(1800.0, 100.0, 7680.0, 100.0);
        assert_eq!(
            placed(reaching, &w),
            Ok(reaching),
            "a monitor has some of it"
        );
        let new = |beside| manage(reply(8100.0, 100.0, None), beside, &w).map(Checked::into_inner);
        assert_eq!(new(None), Ok(reply(1920.0 - REACH, 100.0, None)));
        assert_eq!(new(Some(made)), Ok(reply(8100.0, 100.0, None)));

        // Dark, the monitors are still where it goes.
        w.outputs[0].powered = false;
        assert_eq!(placed(over, &w), Ok(near));
        w.outputs[0].powered = true;

        w.windows[0].output = Some(made);
        assert_eq!(placed(over, &w), Ok(over));
        let past = rect(9919.0, 100.0, 200.0, 100.0);
        assert_eq!(
            placed(past, &w),
            Ok(rect(9920.0 - REACH, 100.0, 200.0, 100.0))
        );
        let back = rect(100.0, 100.0, 200.0, 100.0);
        assert_eq!(placed(back, &w), Ok(back));
    }

    /// The length of the overlap of `[a, a + al)` and `[b, b + bl)`.
    fn overlap(a: f64, al: f64, b: f64, bl: f64) -> f64 {
        ((a + al).min(b + bl) - a.max(b)).max(0.0)
    }

    proptest! {
        /// Whatever finite rectangle a policy asks for, the checked one keeps REACH (or
        /// all of a smaller window) on an output, and checking it again changes nothing.
        #[test]
        fn a_checked_place_is_reachable_and_stays_put(
            x in -1.0e7f64..1.0e7,
            y in -1.0e7f64..1.0e7,
            width in 0.5f64..2.0e4,
            height in 0.5f64..2.0e4,
        ) {
            let w = world();
            let at = placed(rect(x, y, width, height), &w).expect("a finite, positive place");
            let reach = |o: &OutputInfo| {
                overlap(at.x, at.width, o.rect.x, o.rect.width) >= at.width.min(REACH) - 1e-6
                    && overlap(at.y, at.height, o.rect.y, o.rect.height)
                        >= at.height.min(REACH) - 1e-6
            };
            prop_assert!(w.outputs.iter().any(reach), "{at:?}");
            prop_assert_eq!(placed(at, &w), Ok(at));
        }
    }

    // --- Version 2. ---

    use super::{
        GRID_CELLS, MAX_CORNER, MAX_DEPTH, MAX_GROUPS, MAX_NAME, MAX_RULES, MAX_ZONES, RefusedPart,
        clipped, declarations_refused, version,
    };
    use crate::contract::{
        AnimationRule, AnimationSpec, AnimationTrigger, CubicBezier, Curve, DeclarationKind,
        DeclarationRefusal, Effect, EffectId, EffectParams, FractionRect, GridCell, GroupDecl,
        GroupId, RefusedDeclaration, SlideParams, SnapEdge, SnapResult, SnapTrigger, SnapZone,
        SnapZoneId, Spring, WindowMatch,
    };
    use crate::transition::Kind;

    fn spec(effect: Effect) -> AnimationSpec {
        AnimationSpec {
            effect,
            duration_ms: 200,
            curve: None,
            params: None,
            user_effect: None,
        }
    }

    fn group(id: u32, connector: Option<&str>, cell: Option<(u32, u32)>) -> GroupDecl {
        GroupDecl {
            id: GroupId(id),
            name: String::new(),
            output: connector.map(|c| HeadIdentity {
                make: String::new(),
                model: String::new(),
                serial: String::new(),
                connector: c.into(),
            }),
            cell: cell.map(|(column, row)| GridCell { column, row }),
        }
    }

    /// `world` with groups 1 (any output) and 2 (OUT-1's).
    fn grouped() -> World {
        World {
            groups: vec![group(1, None, Some((0, 0))), group(2, Some("OUT-1"), None)],
            ..world()
        }
    }

    fn refused_items(checked: &Checked<Command>) -> Vec<(DeclarationKind, u32)> {
        checked.refused().iter().filter_map(|p| p.item).collect()
    }

    #[test]
    fn a_session_refuses_commands_of_a_later_version() {
        let reset = Command::ResetDeclarations;
        assert_eq!(
            version(&reset, 1),
            Err(Rejected::NotInVersion {
                needs: 2,
                chosen: 1
            })
        );
        assert_eq!(version(&reset, 2), Ok(()));
        assert_eq!(version(&place(rect(0.0, 0.0, 9.0, 9.0)), 1), Ok(()));
        let animated = Command::Place {
            id: KNOWN,
            rect: rect(0.0, 0.0, 9.0, 9.0),
            transition: Some(spec(Effect::Crossfade)),
        };
        assert_eq!(
            version(&animated, 1),
            Err(Rejected::NotInVersion {
                needs: 2,
                chosen: 1
            }),
            "a transition is version 2's"
        );
    }

    #[test]
    fn a_window_s_group_is_a_declared_one() {
        let w = grouped();
        let set = |id, group: Option<u32>| {
            command(
                Command::SetGroup {
                    id,
                    group: group.map(GroupId),
                },
                &w,
            )
            .map(Checked::into_inner)
        };
        assert_eq!(set(UNKNOWN, Some(1)), Err(Rejected::UnknownWindow(UNKNOWN)));
        assert_eq!(set(KNOWN, Some(9)), Err(Rejected::UnknownGroup(GroupId(9))));
        assert!(set(KNOWN, Some(2)).is_ok());
        assert!(set(KNOWN, None).is_ok(), "no group");
    }

    #[test]
    fn an_output_shows_a_declared_group_of_its_own() {
        let w = grouped();
        let activate = |output: u32, group: u32| {
            command(
                Command::ActivateGroup {
                    output: PolicyOutputId(output),
                    group: GroupId(group),
                    transition: None,
                },
                &w,
            )
        };
        assert_eq!(
            activate(7, 1).map(Checked::into_inner),
            Err(Rejected::UnknownOutput(PolicyOutputId(7)))
        );
        assert_eq!(
            activate(0, 9).map(Checked::into_inner),
            Err(Rejected::UnknownGroup(GroupId(9)))
        );
        assert_eq!(
            activate(0, 2).map(Checked::into_inner),
            Err(Rejected::GroupNotForOutput {
                group: GroupId(2),
                output: PolicyOutputId(0),
            })
        );
        assert!(activate(1, 2).is_ok());
        assert!(activate(0, 1).is_ok());
    }

    /// A refused transition is left out of the command, which goes on (decision 17).
    #[test]
    fn a_refused_transition_leaves_the_command_without_it() {
        let w = grouped();
        let zap = Some(spec(Effect::Zap));
        let checked = command(
            Command::Place {
                id: KNOWN,
                rect: rect(10.0, 10.0, 50.0, 50.0),
                transition: zap,
            },
            &w,
        )
        .expect("the place goes on");
        assert_eq!(
            checked.get(),
            &Command::Place {
                id: KNOWN,
                rect: rect(10.0, 10.0, 50.0, 50.0),
                transition: None,
            }
        );
        assert_eq!(
            checked.refused(),
            [RefusedPart {
                item: None,
                why: Rejected::EffectNotFor {
                    effect: Effect::Zap,
                    kind: Kind::Resize,
                },
            }]
        );
        assert_eq!(declarations_refused(checked.refused()), [], "only logged");
        let minimized = command(
            Command::SetMinimized {
                id: KNOWN,
                minimized: true,
                transition: Some(spec(Effect::Unspecified)),
            },
            &w,
        )
        .expect("a minimize");
        assert_eq!(
            minimized.into_inner(),
            Command::SetMinimized {
                id: KNOWN,
                minimized: true,
                transition: None,
            },
            "not specified"
        );
    }

    #[test]
    fn a_manage_reply_leaves_out_what_it_may_not_have() {
        let w = grouped();
        let asked = ManageReply {
            open: Some(AnimationSpec {
                params: Some(EffectParams::Slide(SlideParams { gap_px: 3 })),
                ..spec(Effect::Zoom)
            }),
            group: Some(GroupId(9)),
            ..reply(100.0, 100.0, None)
        };
        let checked = manage(asked, None, &w).expect("the placement goes on");
        assert_eq!(checked.get(), &reply(100.0, 100.0, None));
        assert_eq!(checked.refused().len(), 2);
        let fine = ManageReply {
            open: Some(spec(Effect::Fade)),
            group: Some(GroupId(1)),
            tiled: TiledEdges::ALL,
            ..reply(100.0, 100.0, None)
        };
        assert_eq!(
            manage(fine.clone(), None, &w).map(Checked::into_inner),
            Ok(fine)
        );
    }

    /// A transition that names a declared effect (`user_effect`) and leaves the built-in effect
    /// unspecified, as the SDK's `Transition.Unspecified with { UserEffect = … }` writes it:
    /// its duration past the cap, its Bézier curve's x past 0..=1.
    fn declared_alone() -> AnimationSpec {
        AnimationSpec {
            duration_ms: 99_999,
            curve: Some(Curve::Bezier(CubicBezier {
                x1: 2.0,
                y1: 0.5,
                x2: -1.0,
                y2: 1.0,
            })),
            user_effect: Some(EffectId(1)),
            ..spec(Effect::Unspecified)
        }
    }

    /// [`declared_alone`] as kokeWM takes it: clamped.
    fn declared_alone_checked() -> AnimationSpec {
        AnimationSpec {
            duration_ms: crate::transition::MAX_DURATION_MS,
            curve: Some(Curve::Bezier(CubicBezier {
                x1: 1.0,
                y1: 0.5,
                x2: 0.0,
                y2: 1.0,
            })),
            ..declared_alone()
        }
    }

    /// CX2-2: a command's transition that names a declared effect alone keeps it (proto and
    /// the SDK run `user_effect` instead of `effect`), checked as any spec is.
    #[test]
    fn a_commands_transition_of_a_declared_effect_alone_keeps_it() {
        let w = grouped();
        let minimized = command(
            Command::SetMinimized {
                id: KNOWN,
                minimized: true,
                transition: Some(declared_alone()),
            },
            &w,
        )
        .expect("a minimize");
        assert_eq!(
            minimized.into_inner(),
            Command::SetMinimized {
                id: KNOWN,
                minimized: true,
                transition: Some(declared_alone_checked()),
            }
        );
        let asked = ManageReply {
            open: Some(declared_alone()),
            ..reply(100.0, 100.0, None)
        };
        let opened = manage(asked, None, &w).expect("the placement goes on");
        assert_eq!(opened.get().open, Some(declared_alone_checked()));
        assert!(opened.refused().is_empty());
    }

    /// CX2-2: a rule keeps a declared effect with the spec it checked (its duration clamped,
    /// its curve checked); a rule whose spec is refused (a NaN spring), or that specifies
    /// nothing, is the unspecified spec alone: nothing of what was refused or left unchecked
    /// stays, its declared effect neither.
    #[test]
    fn a_rule_keeps_only_what_its_check_took() {
        let rule = |spec| AnimationRule {
            spec,
            ..close_rule("foot", Effect::Fade)
        };
        let nan_spring = AnimationSpec {
            curve: Some(Curve::Spring(Spring {
                stiffness: f64::NAN,
                damping: 1.0,
                mass: 1.0,
            })),
            user_effect: Some(EffectId(2)),
            ..spec(Effect::Fade)
        };
        let unspecified = AnimationSpec {
            duration_ms: 99_999,
            ..spec(Effect::Unspecified)
        };
        let rules = vec![rule(declared_alone()), rule(nan_spring), rule(unspecified)];
        let checked = command(Command::SetAnimationRules(rules), &world()).expect("rules");
        let Command::SetAnimationRules(taken) = checked.get() else {
            panic!("rules stay rules");
        };
        let nothing = AnimationSpec {
            duration_ms: 0,
            ..spec(Effect::Unspecified)
        };
        assert_eq!(
            taken.iter().map(|r| r.spec.clone()).collect::<Vec<_>>(),
            [declared_alone_checked(), nothing.clone(), nothing]
        );
    }

    fn close_rule(app_id: &str, effect: Effect) -> AnimationRule {
        AnimationRule {
            trigger: AnimationTrigger::Close,
            window_match: Some(WindowMatch {
                app_id: app_id.into(),
                roles: Vec::new(),
            }),
            spec: spec(effect),
        }
    }

    /// Item by item: past the cap and a long app id are left out; a refused spec stays as
    /// not specified (the rule still matches first, and the configuration decides).
    #[test]
    fn a_declaration_of_rules_refuses_item_by_item() {
        let mut rules = vec![
            close_rule("foot", Effect::Zap),
            close_rule(&"a".repeat(MAX_NAME + 1), Effect::Fade),
            close_rule("mpv", Effect::Slide),
        ];
        rules.extend((3..MAX_RULES + 2).map(|_| close_rule("", Effect::Fade)));
        let checked = command(Command::SetAnimationRules(rules), &world()).expect("rules");
        let Command::SetAnimationRules(taken) = checked.get() else {
            panic!("rules stay rules");
        };
        assert_eq!(taken.len(), MAX_RULES - 1);
        assert_eq!(taken[0], close_rule("foot", Effect::Zap));
        assert_eq!(
            taken[1],
            AnimationRule {
                spec: AnimationSpec {
                    duration_ms: 0,
                    ..spec(Effect::Unspecified)
                },
                ..close_rule("mpv", Effect::Unspecified)
            }
        );
        let rule = DeclarationKind::AnimationRule;
        assert_eq!(
            refused_items(&checked),
            [
                (rule, 1),
                (rule, 2),
                (rule, MAX_RULES as u32),
                (rule, MAX_RULES as u32 + 1)
            ]
        );
        assert_eq!(
            declarations_refused(checked.refused())[0],
            RefusedDeclaration {
                kind: rule,
                index: 1,
                detail: Rejected::TooLong {
                    bytes: MAX_NAME + 1,
                    max: MAX_NAME,
                }
                .to_string(),
                reason: Some(DeclarationRefusal::Invalid),
                image: Vec::new(),
                declared_id: None,
                shader: Vec::new(),
                slot: None,
            }
        );
    }

    fn zone(id: u32, depth: f64, result: SnapResult) -> SnapZone {
        SnapZone {
            id: SnapZoneId(id),
            outputs: Vec::new(),
            trigger: SnapTrigger {
                edge: SnapEdge::Left,
                depth,
                corner: 0.0,
                inner_edges: true,
            },
            result,
            transition: None,
        }
    }

    /// A snap zone's transition that names a declared effect makes its DeclareSnapZones version
    /// 4's, as a rule's makes its SetAnimationRules: a session of version 3 (the frozen stage-3
    /// surface has no `user_effect`) refuses it whole rather than taking the declared effect,
    /// whose spec CX2-2 now checks.
    #[test]
    fn a_snap_zone_naming_a_declared_effect_is_version_4_s() {
        let named = |effect| SnapZone {
            transition: Some(AnimationSpec {
                user_effect: Some(EffectId(1)),
                ..spec(effect)
            }),
            ..zone(1, 8.0, fraction(0.0, 0.0, 0.5, 1.0))
        };
        let not_in_3 = Err(Rejected::NotInVersion {
            needs: 4,
            chosen: 3,
        });
        for effect in [Effect::Unspecified, Effect::Fade] {
            let zones = Command::DeclareSnapZones(vec![
                zone(2, 8.0, fraction(0.5, 0.0, 0.5, 1.0)),
                named(effect),
            ]);
            assert_eq!(version(&zones, 3), not_in_3);
            assert_eq!(version(&zones, 4), Ok(()));
        }
        let plain = Command::DeclareSnapZones(vec![SnapZone {
            transition: Some(spec(Effect::Fade)),
            ..zone(1, 8.0, fraction(0.0, 0.0, 0.5, 1.0))
        }]);
        assert_eq!(version(&plain, 2), Ok(()));
    }

    fn fraction(x: f64, y: f64, width: f64, height: f64) -> SnapResult {
        SnapResult::Rect(FractionRect {
            x,
            y,
            width,
            height,
        })
    }

    #[test]
    fn a_declaration_of_snap_zones_clamps_and_refuses_item_by_item() {
        let deep = SnapZone {
            trigger: SnapTrigger {
                corner: 1.0e6,
                ..zone(1, 5000.0, SnapResult::Maximize).trigger
            },
            ..zone(1, 5000.0, SnapResult::Maximize)
        };
        let mut zones = vec![
            deep,
            zone(2, -3.0, fraction(-0.5, 0.25, 0.5, 2.0)),
            zone(1, 10.0, SnapResult::Maximize),
            zone(3, f64::NAN, SnapResult::Maximize),
            zone(4, 10.0, fraction(0.0, 0.0, 0.0, 1.0)),
            zone(5, 10.0, fraction(1.5, 0.0, 0.5, -1.0)),
            zone(6, 10.0, fraction(0.0, f64::INFINITY, 0.5, 1.0)),
            SnapZone {
                transition: Some(spec(Effect::Slide)),
                ..zone(7, 10.0, SnapResult::Maximize)
            },
        ];
        zones.extend((100..100 + MAX_ZONES as u32).map(|id| zone(id, 10.0, SnapResult::Maximize)));
        let checked = command(Command::DeclareSnapZones(zones), &world()).expect("zones");
        let Command::DeclareSnapZones(taken) = checked.get() else {
            panic!("zones stay zones");
        };
        assert_eq!(taken.len(), MAX_ZONES - 5, "five refused before the cap");
        assert_eq!(taken[0].trigger.depth, MAX_DEPTH);
        assert_eq!(taken[0].trigger.corner, MAX_CORNER);
        assert_eq!(taken[1].trigger.depth, 0.0);
        assert_eq!(taken[1].result, fraction(0.0, 0.25, 0.5, 1.0));
        assert_eq!(taken[2].id, SnapZoneId(7));
        assert_eq!(
            taken[2].transition, None,
            "a refused transition is not specified"
        );
        let kind = DeclarationKind::SnapZone;
        let mut expected = vec![
            (kind, 2),
            (kind, 3),
            (kind, 4),
            (kind, 5),
            (kind, 6),
            (kind, 7),
        ];
        expected.extend((MAX_ZONES as u32..MAX_ZONES as u32 + 8).map(|i| (kind, i)));
        assert_eq!(refused_items(&checked), expected);
    }

    #[test]
    fn a_declaration_of_groups_refuses_item_by_item() {
        let mut groups = vec![
            group(1, None, Some((0, 0))),
            group(2, Some("OUT-1"), Some((0, 0))),
            group(1, None, Some((1, 0))),
            group(3, None, Some((0, 0))),
            group(4, None, Some((GRID_CELLS, 0))),
            group(5, None, Some((0, GRID_CELLS - 1))),
            GroupDecl {
                name: "n".repeat(MAX_NAME + 1),
                ..group(6, None, None)
            },
        ];
        groups.extend((100..100 + MAX_GROUPS as u32).map(|id| group(id, None, None)));
        let checked = command(Command::DeclareGroups(groups), &world()).expect("groups");
        let Command::DeclareGroups(taken) = checked.get() else {
            panic!("groups stay groups");
        };
        let ids: Vec<u32> = taken.iter().take(4).map(|g| g.id.0).collect();
        assert_eq!(
            ids,
            [1, 2, 5, 100],
            "another monitor's group may share a cell"
        );
        let kind = DeclarationKind::Group;
        let mut expected = vec![(kind, 2), (kind, 3), (kind, 4), (kind, 6)];
        expected.extend((MAX_GROUPS as u32..MAX_GROUPS as u32 + 7).map(|i| (kind, i)));
        assert_eq!(refused_items(&checked), expected);
        assert_eq!(taken.len(), MAX_GROUPS - 4);
    }

    #[test]
    fn each_part_of_a_groups_monitor_is_bounded_as_its_name() {
        let on = |bytes: usize, part: fn(&mut HeadIdentity) -> &mut String| {
            let mut group = group(1, Some("OUT-1"), None);
            let output = group.output.as_mut().expect("a monitor");
            *part(output) = "m".repeat(bytes);
            let checked = command(Command::DeclareGroups(vec![group]), &world());
            refused_items(&checked.expect("groups"))
        };
        let parts: [fn(&mut HeadIdentity) -> &mut String; 4] = [
            |id| &mut id.make,
            |id| &mut id.model,
            |id| &mut id.serial,
            |id| &mut id.connector,
        ];
        for part in parts {
            assert!(on(MAX_NAME, part).is_empty(), "taken");
            let refused = on(MAX_NAME + 1, part);
            assert_eq!(refused, [(DeclarationKind::Group, 0)]);
        }
    }

    #[test]
    fn a_text_is_clipped_at_a_character() {
        assert_eq!(clipped("abc", 5), "abc");
        assert_eq!(clipped("abcdef", 3), "abc");
        assert_eq!(clipped("aé", 2), "a", "é is two bytes");
        assert_eq!(clipped("aé", 3), "aé");
        assert_eq!(clipped("", 0), "");
    }
}
