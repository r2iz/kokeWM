// SPDX-License-Identifier: GPL-3.0-or-later
//! The only conversion between the window manager and the policy contract (m2-plan 3.10):
//! window and output ids, rectangles, the world, the events, and the checked commands and
//! replies as what the app applies. Neither side knows the other's types.

use std::time::Duration;

use koke_geom::{GeomError, GlobalLogical, Point, Rect, Size};
use koke_policy::check::{self, Checked};
use koke_policy::contract::{
    self, ActivationSource, ActivationToken, AnimationSpec, BindingDecl, BindingRefusal,
    ChangeReason, Command, CubicBezier, Curve, DecorationMode, EffectParams, Event, FractionRect,
    GridCell, GroupDecl, HeadIdentity, Home, HoverCause, InteractiveKind, ManageHints, ManageReply,
    OutputInfo, OwnerKind, PolicyOutputId, PolicyWindowId, RefusedBinding, RequestKind,
    SessionEvent, SlideParams, SnapEdge, SnapResult, SnapZone, SnapZoneId, SqueezimizeParams,
    WindowAction, WindowInfo, WindowState, World, ZoomParams,
};
use koke_policy::contract::{FullscreenAction, ToplevelAction, ToplevelRequest};
use koke_policy::groups::{self, GroupMove};
use koke_policy::transition::{self, Chosen, DeclaredEffects};

use super::bindings::Refused;
use super::toplevel::TaskbarAction;
use crate::app::activation::TokenClaim;
use crate::app::focus::FocusTarget;
use crate::app::outputs::OutputEntry;
use crate::app::overview::Picked;
use crate::app::transitions::{
    Animation, AnimationCurve, AnimationEffect, RuleTiming, TransitionChoice, TransitionTarget,
};
use crate::decor;
use crate::input::OutputId;
use crate::input::binding::Tier;
use crate::input::hover;
use crate::input::table::{BindingRefused, DeclareError};
use crate::output::configure;
use crate::wm::groups::{GroupId, GroupSpec};
use crate::wm::interactive::{Interaction, ResizeEdges};
use crate::wm::ops::{TiledEdges, WindowMode, WmOp};
use crate::wm::snap;
use crate::wm::{ClientFacts, Snapshot, ToplevelTag, WindowId, WindowView};

/// What happened to the windows or the outputs, which the policy is told of.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Change {
    Mapped(WindowId),
    Unmapped(WindowId),
    Focus(Option<WindowId>),
    /// The window's client took a new size.
    Resized(WindowId),
    /// The window's client changed its state (asked for fullscreen, say).
    ClientChanged(WindowId),
    Outputs,
    /// Every modifier key is up.
    ModifiersReleased,
    /// The user started moving or resizing the window.
    InteractiveStarted(WindowId, Interaction),
    /// The user changed the window: a move or resize of it ended (or was cancelled) and it
    /// is where it went (snapped to the zone, if a zone took it), or a button of its
    /// decoration changed its state.
    Interactive(WindowId, Option<u32>),
    /// kokeWM moved the window off a monitor that went (its home says where it was).
    Rehomed(WindowId),
    /// An open overview mode sent the window into a group, or placed it (version 5's mode
    /// with it; m8-plan 3.3, J-8444).
    OverviewSent(WindowId, koke_policy::contract::OverviewModeId),
    /// The screen was locked or unlocked.
    Session(SessionEvent),
    /// The window under the pointer (`None`: none), told for the cause (`input::hover`).
    Hover(Option<WindowId>, hover::HoverCause),
    /// A client rang the bell, for the window if it named one.
    Bell(Option<WindowId>),
}

/// What the app does for a checked command.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Effect {
    Wm(WmOp),
    WarpCursor(Point<f64, GlobalLogical>),
    /// The edges the policy says the window is tiled at.
    Tiled(WindowId, TiledEdges),
    Close(WindowId),
    CancelInteractive(WindowId),
    Spawn(Vec<String>),
    SetBindings(Vec<BindingDecl>),
    /// The policy's tag of the window.
    Tag(WindowId, String),
    /// How the next change of what it names is animated.
    Transition(TransitionTarget, TransitionChoice),
    /// The next change of the window's size state is animated as the policy's rules of
    /// trigger `STATE` choose when the effect applies: after the effects before it in its
    /// batch (the commands decided along a taskbar's request: J-3840, CP-M6-2 E2-3).
    StateTransitionByRules(WindowId),
    /// The policy's answer to an open declared overview mode's Custom action (version 4).
    OverviewAnswer(koke_policy::contract::OverviewCommand),
}

/// Where a new window goes and how it starts, as the policy decided.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placement {
    pub(crate) at: Point<f64, GlobalLogical>,
    /// `None`: the size its client chooses.
    pub(crate) size: Option<Size<f64, GlobalLogical>>,
    pub(crate) mode: WindowMode,
    pub(crate) focus: bool,
    /// Who decorates it when its client states no wish.
    pub(crate) decoration: decor::Mode,
    /// How it opens.
    pub(crate) open: TransitionChoice,
    /// Its group; `None`: the group its output shows.
    pub(crate) group: Option<GroupId>,
    /// The edges its initial configure says it is tiled at.
    pub(crate) tiled: TiledEdges,
}

/// What kokeWM knows of a window before it maps.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NewWindow {
    pub(crate) facts: ClientFacts,
    /// The size its client chose, if it chose one.
    pub(crate) size: Option<Size<f64, GlobalLogical>>,
    pub(crate) min_size: Option<Size<f64, GlobalLogical>>,
    pub(crate) max_size: Option<Size<f64, GlobalLogical>>,
    /// The size mode its client asked for.
    pub(crate) requested: WindowMode,
    /// What its client tagged it with.
    pub(crate) toplevel_tag: ToplevelTag,
}

pub(crate) fn policy_window(id: WindowId) -> PolicyWindowId {
    let (index, generation) = id.parts();
    PolicyWindowId { index, generation }
}

/// Output `id` as the contract has it.
pub(crate) fn policy_output(id: OutputId) -> PolicyOutputId {
    PolicyOutputId(id.0)
}

pub(crate) fn window(id: PolicyWindowId) -> WindowId {
    let PolicyWindowId { index, generation } = id;
    WindowId::from_parts(index, generation)
}

pub(crate) fn policy_rect(rect: Rect<f64, GlobalLogical>) -> contract::Rect {
    contract::Rect {
        x: rect.left(),
        y: rect.top(),
        width: rect.width(),
        height: rect.height(),
    }
}

pub(crate) fn rect(rect: contract::Rect) -> Result<Rect<f64, GlobalLogical>, GeomError> {
    let contract::Rect {
        x,
        y,
        width,
        height,
    } = rect;
    Rect::new(Point::new(x, y), Size::new(width, height)?)
}

/// The world as the policy sees it: the window manager's `snapshot`, the `outputs`, what
/// holds the keyboard and where the pointer is. Every world the app makes has a new
/// `serial`. A window's home is where it goes back to on its monitor as the monitor is now,
/// at the window's mode now, while the monitor is there; else where it was when the monitor
/// went (ADR-022's dated note, the user's U2).
pub(crate) fn world<'a, S>(
    serial: u64,
    snapshot: &Snapshot,
    outputs: impl Iterator<Item = (OutputId, &'a OutputEntry)>,
    keyboard: Option<&FocusTarget<S>>,
    pointer: Point<f64, GlobalLogical>,
) -> World {
    let shown = |id: OutputId| {
        snapshot
            .shown_groups
            .iter()
            .find(|(output, _)| *output == id)
            .map(|&(_, group)| policy_group(group))
    };
    let entries: Vec<(OutputId, &OutputEntry)> = outputs.collect();
    let monitors: Vec<Monitor<'_>> = entries
        .iter()
        .map(|(_, entry)| Monitor {
            head: &entry.identity,
            area: entry.frame.logical_rect().to_f64(),
            usable: entry.usable.to_f64(),
        })
        .collect();
    let outputs: Vec<OutputInfo> = entries
        .iter()
        .map(|&(id, entry)| OutputInfo {
            active_group: shown(id),
            ..output_info(id, entry)
        })
        .collect();
    let windows = snapshot
        .windows
        .iter()
        .map(|view| window_info(view, &monitors))
        .collect();
    World {
        serial,
        outputs,
        windows,
        stack: snapshot.stack.iter().copied().map(policy_window).collect(),
        window_focus: snapshot.focus.map(policy_window),
        keyboard_owner_kind: owner_kind(keyboard),
        pointer: Some(contract::Point {
            x: pointer.x(),
            y: pointer.y(),
        }),
        groups: snapshot.groups.iter().cloned().map(group_decl).collect(),
    }
}

/// The event the policy is told of for `change`, which `world` already shows; `None` when
/// `world` does not have the window.
pub(crate) fn event(change: Change, world: &World) -> Option<Event> {
    let info = |id: WindowId| {
        let id = policy_window(id);
        world.windows.iter().find(|w| w.id == id).cloned()
    };
    Some(match change {
        Change::Mapped(id) => Event::WindowMapped(info(id)?),
        Change::Unmapped(id) => Event::WindowUnmapped(policy_window(id)),
        Change::Focus(id) => Event::FocusChanged(id.map(policy_window)),
        Change::Resized(id) => {
            let info = info(id)?;
            Event::GeometryTaken {
                id: info.id,
                rect: info.rect,
            }
        }
        Change::ClientChanged(id) => Event::WindowChanged {
            info: info(id)?,
            reason: ChangeReason::Client,
            snap_zone: None,
            overview: None,
        },
        Change::Outputs => Event::OutputsChanged(world.outputs.clone()),
        Change::ModifiersReleased => Event::ModifiersReleased,
        Change::InteractiveStarted(id, interaction) => Event::InteractiveStarted {
            id: policy_window(id),
            kind: interactive_kind(interaction),
            pointer: world.pointer,
        },
        Change::Interactive(id, zone) => Event::WindowChanged {
            info: info(id)?,
            reason: ChangeReason::Interactive,
            snap_zone: zone.map(SnapZoneId),
            overview: None,
        },
        Change::Rehomed(id) => Event::WindowChanged {
            info: info(id)?,
            reason: ChangeReason::Rehomed,
            snap_zone: None,
            overview: None,
        },
        Change::OverviewSent(id, mode) => Event::WindowChanged {
            info: info(id)?,
            reason: ChangeReason::Interactive,
            snap_zone: None,
            overview: Some(mode),
        },
        Change::Session(session) => Event::Session(session),
        Change::Hover(window, cause) => Event::PointerHover {
            window: window.map(policy_window),
            cause: hover_cause(cause),
            pointer: world.pointer?,
        },
        Change::Bell(window) => Event::Bell(window.map(policy_window)),
    })
}

fn hover_cause(cause: hover::HoverCause) -> HoverCause {
    match cause {
        hover::HoverCause::Motion => HoverCause::Motion,
        hover::HoverCause::Scene => HoverCause::Scene,
        hover::HoverCause::MotionUnfocused => HoverCause::MotionUnfocused,
    }
}

/// The command a binding's `action` is on `window` (the focused one).
pub(crate) fn on_window(action: WindowAction, window: WindowId) -> Command {
    let id = policy_window(window);
    match action {
        WindowAction::Close => Command::Close { id },
        WindowAction::Raise => Command::Raise { id },
        WindowAction::Lower => Command::Lower { id },
        WindowAction::SetState(state) => Command::SetState {
            id,
            state,
            transition: None,
        },
        WindowAction::SetMinimized(minimized) => Command::SetMinimized {
            id,
            minimized,
            transition: None,
        },
    }
}

/// The request to activate window `id`, which a client asked for with a token of `claim`
/// (whose press version 5 alone is told: `koke_policy::tier`).
pub(crate) fn activate(id: WindowId, claim: TokenClaim) -> RequestKind {
    let TokenClaim {
        from_focused,
        from_press,
    } = claim;
    RequestKind::Activate {
        id: policy_window(id),
        token: Some(ActivationToken {
            from_focused,
            from_press,
        }),
        source: Some(ActivationSource::Client),
        mode: None,
    }
}

/// The request to activate window `id`, which the user picked with a switcher or in an
/// overview (`mode`: the declared overview mode it was picked in; version 4, J-6696).
pub(crate) fn activate_picked(
    id: WindowId,
    picked: Picked,
    mode: Option<koke_policy::contract::OverviewModeId>,
) -> RequestKind {
    RequestKind::Activate {
        id: policy_window(id),
        token: None,
        source: Some(match picked {
            Picked::Switcher => ActivationSource::Switcher,
            Picked::Overview => ActivationSource::Overview,
        }),
        mode,
    }
}

/// The request of what a taskbar asks of window `id` (`action`): an output kokeWM does not
/// show (`known` says which it does) is none, the window's own.
pub(crate) fn toplevel(
    id: WindowId,
    action: TaskbarAction,
    known: impl Fn(OutputId) -> bool,
) -> RequestKind {
    let action = match action {
        TaskbarAction::Activate => ToplevelAction::Activate,
        TaskbarAction::Close => ToplevelAction::Close,
        TaskbarAction::SetMinimized(minimized) => ToplevelAction::SetMinimized(minimized),
        TaskbarAction::SetMaximized(maximized) => ToplevelAction::SetMaximized(maximized),
        TaskbarAction::SetFullscreen { fullscreen, output } => {
            ToplevelAction::SetFullscreen(FullscreenAction {
                fullscreen,
                output: output
                    .filter(|&output| fullscreen && known(output))
                    .map(|output| PolicyOutputId(output.0)),
            })
        }
    };
    RequestKind::Toplevel(ToplevelRequest {
        id: policy_window(id),
        action,
    })
}

/// What the policy is asked about new window `id`, with the pointer at `pointer`.
pub(crate) fn manage(id: WindowId, new: &NewWindow, pointer: contract::Point) -> RequestKind {
    let NewWindow {
        facts,
        size,
        min_size,
        max_size,
        requested,
        toplevel_tag:
            ToplevelTag {
                tag: toplevel_tag,
                description,
            },
    } = new;
    let ClientFacts {
        app_id,
        title,
        parent,
        modal: _,
        above: _,
    } = facts;
    RequestKind::Manage {
        id: policy_window(id),
        hints: ManageHints {
            app_id: check::clipped(app_id, check::MAX_APP_ID).to_owned(),
            title: check::clipped(title, check::MAX_TITLE).to_owned(),
            parent: parent.map(policy_window),
            size: size.map(policy_size),
            min_size: min_size.map(policy_size),
            max_size: max_size.map(policy_size),
            requested: policy_state(*requested),
            modal: is_modal(facts),
            toplevel_tag: toplevel_tag.clone(),
            toplevel_description: description.clone(),
        },
        pointer: Some(pointer),
    }
}

/// Why the app does nothing for a checked command.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub(crate) enum EffectError {
    #[error(transparent)]
    Geom(#[from] GeomError),
    /// A declaration or an overlay: a batch takes it apart from its commands
    /// (`koke_policy::bundle`).
    #[error("{0} is no change of the windows: a batch takes it apart")]
    Declaration(&'static str),
}

/// What the app does for `command`: what it changes, after how that change is animated when
/// the command says (its transition).
pub(crate) fn effects(
    command: Checked<Command>,
    declared: &impl DeclaredEffects,
) -> Result<Vec<Effect>, EffectError> {
    let animated = |target, spec: Option<AnimationSpec>, op| {
        let choice = transition_choice(transition::by_command(spec.as_ref(), declared));
        vec![Effect::Transition(target, choice), Effect::Wm(op)]
    };
    Ok(match command.into_inner() {
        Command::Place {
            id,
            rect: r,
            transition,
        } => animated(
            TransitionTarget::Resize(window(id)),
            transition,
            WmOp::Place(window(id), rect(r)?),
        ),
        Command::SetState {
            id,
            state,
            transition,
        } => animated(
            TransitionTarget::Resize(window(id)),
            transition,
            WmOp::SetMode(window(id), mode(state)),
        ),
        Command::SetMinimized {
            id,
            minimized,
            transition,
        } => animated(
            TransitionTarget::Minimize(window(id)),
            transition,
            WmOp::SetMinimized(window(id), minimized),
        ),
        Command::ActivateGroup {
            output,
            group,
            transition,
        } => animated(
            TransitionTarget::GroupSwitch(OutputId(output.0)),
            transition,
            WmOp::ShowGroup(OutputId(output.0), Some(GroupId(group.0))),
        ),
        Command::SetGroup { id, group } => vec![Effect::Wm(WmOp::SetGroup(
            window(id),
            group.map(|g| GroupId(g.0)),
        ))],
        Command::Focus { id } => vec![Effect::Wm(WmOp::Focus(Some(window(id))))],
        Command::Raise { id } => vec![Effect::Wm(WmOp::Raise(window(id)))],
        Command::Lower { id } => vec![Effect::Wm(WmOp::Lower(window(id)))],
        Command::SetVisible { id, visible } => {
            vec![Effect::Wm(WmOp::SetHidden(window(id), !visible))]
        }
        Command::Close { id } => vec![Effect::Close(window(id))],
        Command::CancelInteractive { id } => vec![Effect::CancelInteractive(window(id))],
        Command::WarpCursor(at) => vec![Effect::WarpCursor(Point::new(at.x, at.y))],
        Command::SetTiled { id, edges } => vec![Effect::Tiled(window(id), tiled(edges))],
        Command::Spawn { argv } => vec![Effect::Spawn(argv)],
        Command::SetBindings(bindings) => vec![Effect::SetBindings(bindings)],
        Command::SetTag { id, tag } => vec![Effect::Tag(window(id), tag)],
        declaration @ (Command::ResetDeclarations
        | Command::SetAnimationRules(_)
        | Command::DeclareSnapZones(_)
        | Command::DeclareGroups(_)
        | Command::UiDeclare(_)
        | Command::UiPatch(_)
        | Command::DeclareCursor(_)
        | Command::DeclareEffect(_)
        | Command::DeclareSimulation(_)
        | Command::SetSimulationRules(_)
        | Command::DeclareOverview(_)
        | Command::ShowOverlay(_)) => {
            return Err(EffectError::Declaration(declaration.name()));
        }
        // An answer to an open declared mode's Custom action: the app applies it at most once
        // (`app::overview::open`).
        Command::Overview(answer) => vec![Effect::OverviewAnswer(answer)],
    })
}

/// The effect of a group kokeWM moves after a batch (`koke_policy::groups::moves`).
pub(crate) fn group_move(group_move: GroupMove) -> Effect {
    Effect::Wm(match group_move {
        GroupMove::Window { id, group } => WmOp::SetGroup(window(id), group.map(|g| GroupId(g.0))),
        GroupMove::Output { id, group } => {
            WmOp::ShowGroup(OutputId(id.0), group.map(|g| GroupId(g.0)))
        }
    })
}

/// A group as the window manager keeps it.
pub(crate) fn group_spec(decl: GroupDecl) -> GroupSpec {
    let GroupDecl {
        id,
        name,
        output,
        cell,
    } = decl;
    GroupSpec {
        id: GroupId(id.0),
        name,
        head: output.map(|head| {
            let HeadIdentity {
                make,
                model,
                serial,
                connector,
            } = head;
            configure::HeadIdentity {
                make,
                model,
                serial,
                connector,
            }
        }),
        cell: cell.map(|GridCell { column, row }| (column, row)),
    }
}

/// A group as the policy declared it.
fn group_decl(spec: GroupSpec) -> GroupDecl {
    let GroupSpec {
        id,
        name,
        head,
        cell,
    } = spec;
    GroupDecl {
        id: policy_group(id),
        name,
        output: head.as_ref().map(head_identity),
        cell: cell.map(|(column, row)| GridCell { column, row }),
    }
}

/// The policy's snap `zones` as the geometry sees them, on `outputs` (a zone that names
/// monitors is on the outputs it names).
pub(crate) fn snap_zones<'a>(
    zones: &[SnapZone],
    outputs: impl Iterator<Item = (OutputId, &'a OutputEntry)>,
) -> Vec<snap::Zone<OutputId>> {
    let outputs: Vec<(OutputId, HeadIdentity)> = outputs
        .map(|(id, entry)| (id, head_identity(&entry.identity)))
        .collect();
    zones
        .iter()
        .map(|zone| {
            let SnapZone {
                id,
                outputs: heads,
                trigger,
                result,
                transition: _,
            } = zone;
            let on = (!heads.is_empty()).then(|| {
                outputs
                    .iter()
                    .filter(|(_, output)| heads.iter().any(|head| groups::names(head, output)))
                    .map(|&(id, _)| id)
                    .collect()
            });
            snap::Zone {
                id: id.0,
                on,
                edge: match trigger.edge {
                    SnapEdge::Top => snap::Edge::Top,
                    SnapEdge::Bottom => snap::Edge::Bottom,
                    SnapEdge::Left => snap::Edge::Left,
                    SnapEdge::Right => snap::Edge::Right,
                    SnapEdge::TopLeft => snap::Edge::TopLeft,
                    SnapEdge::TopRight => snap::Edge::TopRight,
                    SnapEdge::BottomLeft => snap::Edge::BottomLeft,
                    SnapEdge::BottomRight => snap::Edge::BottomRight,
                },
                depth: trigger.depth,
                corner: trigger.corner,
                inner_edges: trigger.inner_edges,
                to: match *result {
                    SnapResult::Maximize => snap::SnapTo::Maximize,
                    SnapResult::Rect(FractionRect {
                        x,
                        y,
                        width,
                        height,
                    }) => snap::SnapTo::Part {
                        x,
                        y,
                        width,
                        height,
                    },
                },
            }
        })
        .collect()
}

/// How a window zone `zone` of `zones` snaps goes there (`SnapZone.transition`).
pub(crate) fn snap_transition(
    zones: &[SnapZone],
    zone: u32,
    declared: &impl DeclaredEffects,
) -> TransitionChoice {
    let spec = zones
        .iter()
        .find(|z| z.id.0 == zone)
        .and_then(|z| z.transition.as_ref());
    transition_choice(transition::by_command(spec, declared))
}

pub(crate) fn policy_group(id: GroupId) -> contract::GroupId {
    contract::GroupId(id.0)
}

/// How a change is animated, as the rules of transitions chose (the spec checked).
pub(crate) fn transition_choice(chosen: Chosen) -> TransitionChoice {
    match chosen {
        Chosen::AtOnce => TransitionChoice::AtOnce,
        Chosen::Configured => TransitionChoice::Configured,
        Chosen::Animate(spec) => match animation(spec) {
            Some(animation) => TransitionChoice::Declared(animation),
            None => TransitionChoice::AtOnce,
        },
        // fx runs the declared effect where it has it (E2); the same spec without it (its
        // built-in `effect`, chosen as a spec that names none) runs otherwise.
        Chosen::Declared(mut spec) => {
            let named = spec.user_effect.take();
            let timing = rule_timing(&spec);
            let otherwise = transition_choice(transition::by_command(
                Some(&spec),
                &transition::NoDeclaredEffects,
            ));
            match named {
                Some(effect) => TransitionChoice::UserEffect {
                    effect: effect.0,
                    otherwise: Box::new(otherwise),
                    timing,
                },
                None => otherwise,
            }
        }
    }
}

/// The duration and curve of `spec` whose `effect` leaves the rest to kokeWM's configuration
/// (`Unspecified`, with a duration of its own): a declared effect's timing (J-6172). A spec of
/// a built-in effect gives its own through that effect.
fn rule_timing(spec: &AnimationSpec) -> Option<RuleTiming> {
    if spec.effect != contract::Effect::Unspecified || spec.duration_ms == 0 {
        return None;
    }
    let animation = animation(AnimationSpec {
        effect: contract::Effect::Fade,
        params: None,
        ..spec.clone()
    })?;
    Some(RuleTiming {
        duration: animation.duration,
        curve: animation.curve,
    })
}

/// The animation `spec` declares; `None` for `Effect::None` (at once) and `Unspecified`.
fn animation(spec: AnimationSpec) -> Option<Animation> {
    let AnimationSpec {
        effect,
        duration_ms,
        curve,
        params,
        // `by_command` took it off: a spec that names a declared effect is `Chosen::Declared`.
        user_effect: _,
    } = spec;
    use contract::Effect as E;
    let effect = match (effect, params) {
        (E::Unspecified | E::None, _) => return None,
        (E::Fade, _) => AnimationEffect::Fade,
        (E::Zoom, Some(EffectParams::Zoom(ZoomParams { from_scale }))) => AnimationEffect::Zoom {
            from_scale: Some(from_scale),
        },
        (E::Zoom, _) => AnimationEffect::Zoom { from_scale: None },
        (E::Zap, _) => AnimationEffect::Zap,
        (E::Squeezimize, Some(EffectParams::Squeezimize(SqueezimizeParams { target }))) => {
            AnimationEffect::Squeezimize {
                target: target.and_then(|r| rect(r).ok()),
            }
        }
        (E::Squeezimize, _) => AnimationEffect::Squeezimize { target: None },
        (E::Slide, Some(EffectParams::Slide(SlideParams { gap_px }))) => {
            AnimationEffect::Slide { gap: Some(gap_px) }
        }
        (E::Slide, _) => AnimationEffect::Slide { gap: None },
        (E::Crossfade, _) => AnimationEffect::Crossfade,
    };
    Some(Animation {
        effect,
        duration: Duration::from_millis(u64::from(duration_ms)),
        curve: match curve {
            None => AnimationCurve::Linear,
            Some(Curve::Spring(contract::Spring {
                stiffness,
                damping,
                mass,
            })) => AnimationCurve::Spring {
                stiffness,
                damping,
                mass,
            },
            Some(Curve::Bezier(CubicBezier { x1, y1, x2, y2 })) => {
                AnimationCurve::Bezier { x1, y1, x2, y2 }
            }
            Some(Curve::Lut(values)) => AnimationCurve::Lut(values),
        },
    })
}

/// What the policy is told of the declarations of its that the key router's table
/// `refused`, in order.
pub(crate) fn bindings_refused(refused: &[Refused]) -> Event {
    Event::BindingsRefused(
        refused
            .iter()
            .map(|Refused { spec, reason }| RefusedBinding {
                spec: spec.clone(),
                reason: match reason {
                    DeclareError::Unreadable(_) => BindingRefusal::Unreadable,
                    DeclareError::Refused(BindingRefused::Held(Tier::Emergency)) => {
                        BindingRefusal::Emergency
                    }
                    DeclareError::Refused(BindingRefused::Held(Tier::Config)) => {
                        BindingRefusal::Configured
                    }
                    // The table holds no policy binding but those declared before it.
                    DeclareError::Refused(BindingRefused::Held(Tier::Policy)) => {
                        BindingRefusal::Duplicate
                    }
                    DeclareError::Refused(BindingRefused::ImeKey) => BindingRefusal::InputMethodKey,
                },
                detail: reason.to_string(),
            })
            .collect(),
    )
}

/// Where the new window goes, as the policy's checked `reply` says.
pub(crate) fn placement(
    reply: Checked<ManageReply>,
    declared: &impl DeclaredEffects,
) -> Result<Placement, GeomError> {
    let ManageReply {
        x,
        y,
        size,
        state,
        focus,
        decoration,
        open,
        group,
        tiled: edges,
    } = reply.into_inner();
    Ok(Placement {
        tiled: tiled(edges),
        open: transition_choice(transition::by_command(open.as_ref(), declared)),
        group: group.map(|g| GroupId(g.0)),
        at: Point::new(x, y),
        size: size
            .map(|contract::Size { width, height }| Size::new(width, height))
            .transpose()?,
        mode: mode(state),
        focus,
        decoration: match decoration {
            DecorationMode::Client => decor::Mode::Client,
            DecorationMode::Server => decor::Mode::Server,
        },
    })
}

/// The edges the policy says a window is tiled at, in the window manager's terms.
fn tiled(
    contract::TiledEdges {
        top,
        bottom,
        left,
        right,
    }: contract::TiledEdges,
) -> TiledEdges {
    TiledEdges {
        left,
        right,
        top,
        bottom,
    }
}

fn output_info(id: OutputId, entry: &OutputEntry) -> OutputInfo {
    OutputInfo {
        id: PolicyOutputId(id.0),
        identity: head_identity(&entry.identity),
        rect: policy_rect(entry.frame.logical_rect().to_f64()),
        usable: policy_rect(entry.usable.to_f64()),
        scale: entry.frame.scale().as_f64(),
        powered: entry.powered,
        active_group: None,
    }
}

/// A monitor connected now, as a window's home reads it.
struct Monitor<'a> {
    head: &'a configure::HeadIdentity,
    area: Rect<f64, GlobalLogical>,
    usable: Rect<f64, GlobalLogical>,
}

/// A window as the policy sees it: its title and app id cut to the contract's caps
/// (ADR-022 decision 17), and its home read on `monitors` (see [`world`]).
fn window_info(view: &WindowView, monitors: &[Monitor<'_>]) -> WindowInfo {
    let WindowView {
        id,
        facts,
        rect,
        mode,
        minimized,
        hidden,
        home,
        tag,
        toplevel_tag:
            ToplevelTag {
                tag: toplevel_tag,
                description,
            },
        group,
        output,
    } = view;
    WindowInfo {
        id: policy_window(*id),
        app_id: check::clipped(&facts.app_id, check::MAX_APP_ID).to_owned(),
        title: check::clipped(&facts.title, check::MAX_TITLE).to_owned(),
        rect: policy_rect(*rect),
        output: output.map(|o| PolicyOutputId(o.0)),
        state: policy_state(*mode),
        minimized: *minimized,
        hidden_by_policy: *hidden,
        parent: facts.parent.map(policy_window),
        home: home.as_ref().map(|home| {
            let back = monitors
                .iter()
                .find(|m| home.is_on(m.head))
                .map_or(home.recorded(), |m| home.place_on(m.area, m.usable, *mode));
            Home {
                head: head_identity(home.head()),
                rect: policy_rect(back),
            }
        }),
        tag: tag.clone(),
        group: group.map(policy_group),
        modal: is_modal(facts),
        toplevel_tag: toplevel_tag.clone(),
        toplevel_description: description.clone(),
    }
}

/// Whether the policy is told a window is modal: xdg-dialog's hint has no effect on a
/// toplevel without a parent.
fn is_modal(facts: &ClientFacts) -> bool {
    facts.modal && facts.parent.is_some()
}

fn head_identity(head: &configure::HeadIdentity) -> HeadIdentity {
    let configure::HeadIdentity {
        make,
        model,
        serial,
        connector,
    } = head;
    HeadIdentity {
        make: make.clone(),
        model: model.clone(),
        serial: serial.clone(),
        connector: connector.clone(),
    }
}

fn interactive_kind(interaction: Interaction) -> InteractiveKind {
    match interaction {
        Interaction::Move => InteractiveKind::Move,
        Interaction::Resize(ResizeEdges {
            left,
            right,
            top,
            bottom,
        }) => InteractiveKind::Resize(contract::ResizeEdges {
            top,
            bottom,
            left,
            right,
        }),
    }
}

fn owner_kind<S>(keyboard: Option<&FocusTarget<S>>) -> OwnerKind {
    match keyboard {
        None | Some(FocusTarget::ImePopup(_)) => OwnerKind::None,
        Some(FocusTarget::Window(_)) => OwnerKind::Window,
        Some(FocusTarget::Popup(_)) => OwnerKind::Popup,
        Some(FocusTarget::Layer(_)) => OwnerKind::Layer,
        Some(FocusTarget::Lock(_)) => OwnerKind::Lock,
    }
}

fn policy_size(size: Size<f64, GlobalLogical>) -> contract::Size {
    contract::Size {
        width: size.w(),
        height: size.h(),
    }
}

fn policy_state(mode: WindowMode) -> WindowState {
    match mode {
        WindowMode::Normal => WindowState::Normal,
        WindowMode::Maximized => WindowState::Maximized,
        WindowMode::Fullscreen => WindowState::Fullscreen,
    }
}

fn mode(state: WindowState) -> WindowMode {
    match state {
        WindowState::Normal => WindowMode::Normal,
        WindowState::Maximized => WindowMode::Maximized,
        WindowState::Fullscreen => WindowMode::Fullscreen,
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
    use koke_policy::check;
    use koke_policy::contract::{
        self, BindingRefusal, Command, DecorationMode, Event, ManageReply, OwnerKind,
        PolicyOutputId, PolicyWindowId, RequestKind, WindowAction, WindowState,
    };
    use koke_policy::transition;
    use proptest::prelude::*;
    use smithay::output::{Output, PhysicalProperties, Subpixel};

    use super::{
        Change, Effect, NewWindow, Placement, bindings_refused, effects, event, group_move,
        group_spec, manage, on_window, placement, policy_rect, policy_window, rect, window, world,
    };
    use crate::app::focus::FocusTarget;
    use crate::app::outputs::Outputs;
    use crate::app::policy::bindings::Refused;
    use crate::app::transitions::{
        Animation, AnimationCurve, AnimationEffect, TransitionChoice, TransitionTarget,
    };
    use crate::input::OutputId;
    use crate::input::binding::{BindingError, Tier};
    use crate::input::table::{BindingRefused, DeclareError};
    use crate::output::configure::{HeadId, HeadIdentity};
    use crate::wm::groups::{GroupId, GroupSpec};
    use crate::wm::interactive::{Interaction, ResizeEdges};
    use crate::wm::ops::{TiledEdges, WindowMode, WmOp};
    use crate::wm::{ClientFacts, Home, Snapshot, ToplevelTag, WindowId, WindowView};

    fn grect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).expect("a valid size")).expect("a valid rect")
    }

    fn outputs() -> Outputs {
        let mut outputs = Outputs::default();
        for (n, x) in [(0, 0), (1, 1920)] {
            let output = Output::new(
                format!("DP-{n}"),
                PhysicalProperties {
                    size: (0, 0).into(),
                    subpixel: Subpixel::Unknown,
                    make: "Maker".into(),
                    model: "27M2V".into(),
                    serial_number: String::new(),
                },
            );
            let frame = OutputFrame::new(
                Point::new(x, 0),
                Size::new(1920, 1080).expect("a valid size"),
                Scale120::from_wire(180).expect("a valid scale"),
                Transform::Normal,
            )
            .expect("a valid frame");
            outputs.add(output, frame, HeadId(n));
        }
        outputs
    }

    fn view(id: WindowId, at: Rect<f64, GlobalLogical>) -> WindowView {
        WindowView {
            id,
            facts: ClientFacts {
                app_id: "foot".into(),
                title: "~".into(),
                parent: None,
                modal: false,
                above: false,
            },
            rect: at,
            mode: WindowMode::Normal,
            minimized: false,
            hidden: false,
            home: None,
            tag: String::new(),
            toplevel_tag: ToplevelTag::default(),
            group: None,
            output: None,
        }
    }

    fn ids() -> (WindowId, WindowId) {
        (WindowId::from_parts(0, 0), WindowId::from_parts(3, 7))
    }

    /// The ids `outputs()` gives its two outputs.
    fn output_ids() -> (OutputId, OutputId) {
        let outputs = outputs();
        let ids: Vec<OutputId> = outputs.iter().map(|(id, _)| id).collect();
        (ids[0], ids[1])
    }

    /// Two windows: one on each output (the second across, mostly on the second, as the
    /// window manager tells).
    fn snapshot() -> Snapshot {
        let (a, b) = ids();
        let (first, second) = output_ids();
        let mut minimized = view(b, grect(1200.0, 100.0, 900.0, 300.0));
        minimized.minimized = true;
        minimized.facts.parent = Some(a);
        minimized.tag = "ws=2,1".into();
        minimized.output = Some(second);
        let mut shown = view(a, grect(10.0, 20.0, 300.0, 200.0));
        shown.output = Some(first);
        Snapshot {
            windows: vec![shown, minimized],
            stack: vec![b, a],
            focus: Some(a),
            groups: Vec::new(),
            shown_groups: Vec::new(),
        }
    }

    #[test]
    fn the_world_shows_the_windows_outputs_focus_and_pointer() {
        let outputs = outputs();
        let (a, b) = ids();
        let keyboard = FocusTarget::<u32>::Window(a);
        let w = world(
            9,
            &snapshot(),
            outputs.iter(),
            Some(&keyboard),
            Point::new(5.0, 6.0),
        );

        assert_eq!(w.serial, 9);
        assert_eq!(w.stack, [policy_window(b), policy_window(a)]);
        assert_eq!(w.window_focus, Some(policy_window(a)));
        assert_eq!(w.keyboard_owner_kind, OwnerKind::Window);
        assert_eq!(w.pointer.map(|p| (p.x, p.y)), Some((5.0, 6.0)));
        assert_eq!(w.outputs.len(), 2);
        let second = &w.outputs[1];
        assert_eq!(second.identity.connector, "DP-1");
        assert_eq!(second.scale, 1.5);
        assert_eq!(
            (second.rect.x, second.rect.width, second.usable.height),
            (1920.0, 1280.0, 720.0),
            "1920x1080 at 1.5"
        );
        assert!(second.powered);

        let first = &w.windows[0];
        assert_eq!(first.id, policy_window(a));
        assert_eq!((first.app_id.as_str(), first.title.as_str()), ("foot", "~"));
        assert_eq!(first.output, Some(w.outputs[0].id));
        assert_eq!(first.state, WindowState::Normal);
        let second_window = &w.windows[1];
        assert_eq!(second_window.output, Some(w.outputs[1].id), "mostly on it");
        assert!(second_window.minimized && !second_window.hidden_by_policy);
        assert_eq!(second_window.parent, Some(policy_window(a)));
        assert_eq!(
            (first.tag.as_str(), second_window.tag.as_str()),
            ("", "ws=2,1")
        );

        let nothing = world::<u32>(10, &snapshot(), outputs.iter(), None, Point::new(0.0, 0.0));
        assert_eq!(nothing.keyboard_owner_kind, OwnerKind::None);
        let popup = FocusTarget::Popup(1u32);
        let grabbed = world(
            11,
            &snapshot(),
            outputs.iter(),
            Some(&popup),
            Point::new(0.0, 0.0),
        );
        assert_eq!(grabbed.keyboard_owner_kind, OwnerKind::Popup);
    }

    /// m7 dog2 (the user's U2): a window's home is told as where it goes back to on its
    /// monitor as the monitor is now, at the window's mode now: exactly where it was on the
    /// same frame, inside the monitor on another one, its usable part for a maximized window;
    /// where it was while the monitor is away.
    #[test]
    fn the_world_told_with_the_outputs_has_the_home_on_the_monitor_as_it_is() {
        let outputs = outputs();
        let dp1 = HeadIdentity {
            make: "Maker".into(),
            model: "27M2V".into(),
            serial: String::new(),
            connector: "DP-1".into(),
        };
        let away = HeadIdentity {
            connector: "DP-7".into(),
            ..dp1.clone()
        };
        let as_it_is = grect(1920.0, 0.0, 1280.0, 720.0);
        let was_larger = grect(1920.0, 0.0, 2560.0, 1440.0);
        let normal = |head: &HeadIdentity, monitor, at| {
            Home::left(head.clone(), monitor, at, WindowMode::Normal, None)
        };
        let homes = [
            normal(&dp1, as_it_is, grect(2000.0, 100.0, 300.0, 200.0)),
            normal(&dp1, was_larger, grect(3800.0, 1200.0, 400.0, 200.0)),
            normal(&away, was_larger, grect(3800.0, 1200.0, 400.0, 200.0)),
            normal(&dp1, as_it_is, grect(2000.0, 100.0, 300.0, 200.0)),
        ];
        let mut snapshot = snapshot();
        let template = snapshot.windows[0].clone();
        snapshot.windows = homes
            .into_iter()
            .zip(0u32..)
            .map(|(home, n)| WindowView {
                id: WindowId::from_parts(10 + n, 0),
                home: Some(home),
                mode: if n == 3 {
                    WindowMode::Maximized
                } else {
                    WindowMode::Normal
                },
                ..template.clone()
            })
            .collect();
        snapshot.stack.clear();
        snapshot.focus = None;

        let w = world::<u32>(1, &snapshot, outputs.iter(), None, Point::new(0.0, 0.0));

        let told: Vec<(String, contract::Rect)> = w
            .windows
            .iter()
            .map(|window| {
                let home = window.home.as_ref().expect("a home");
                (home.head.connector.clone(), home.rect)
            })
            .collect();
        let at = |x: f64, y: f64, width: f64, height: f64| contract::Rect {
            x,
            y,
            width,
            height,
        };
        assert_eq!(
            told,
            [
                ("DP-1".into(), at(2000.0, 100.0, 300.0, 200.0)),
                ("DP-1".into(), at(2800.0, 520.0, 400.0, 200.0)),
                ("DP-7".into(), at(3800.0, 1200.0, 400.0, 200.0)),
                ("DP-1".into(), at(1920.0, 0.0, 1280.0, 720.0)),
            ]
        );
    }

    #[test]
    fn events_carry_the_windows_as_the_world_shows_them() {
        let outputs = outputs();
        let (a, b) = ids();
        let w = world::<u32>(1, &snapshot(), outputs.iter(), None, Point::new(0.0, 0.0));

        assert_eq!(
            event(Change::Mapped(a), &w),
            Some(Event::WindowMapped(w.windows[0].clone()))
        );
        assert_eq!(
            event(Change::Unmapped(b), &w),
            Some(Event::WindowUnmapped(policy_window(b)))
        );
        assert_eq!(
            event(Change::Focus(None), &w),
            Some(Event::FocusChanged(None))
        );
        assert_eq!(
            event(Change::Resized(b), &w),
            Some(Event::GeometryTaken {
                id: policy_window(b),
                rect: w.windows[1].rect
            })
        );
        assert_eq!(
            event(Change::ClientChanged(a), &w),
            Some(Event::WindowChanged {
                info: w.windows[0].clone(),
                reason: contract::ChangeReason::Client,
                snap_zone: None,
                overview: None,
            })
        );
        assert_eq!(
            event(Change::Outputs, &w),
            Some(Event::OutputsChanged(w.outputs.clone()))
        );
        assert_eq!(
            event(Change::ModifiersReleased, &w),
            Some(Event::ModifiersReleased)
        );
        assert_eq!(
            event(Change::Rehomed(b), &w),
            Some(Event::WindowChanged {
                info: w.windows[1].clone(),
                reason: contract::ChangeReason::Rehomed,
                snap_zone: None,
                overview: None,
            })
        );
        let gone = WindowId::from_parts(5, 0);
        assert_eq!(event(Change::Mapped(gone), &w), None);
    }

    #[test]
    fn a_move_or_resize_is_told_as_it_starts_and_ends() {
        let outputs = outputs();
        let (a, _) = ids();
        let w = world::<u32>(1, &snapshot(), outputs.iter(), None, Point::new(0.0, 0.0));
        let corner = ResizeEdges {
            left: true,
            right: false,
            top: false,
            bottom: true,
        };

        assert_eq!(
            event(Change::InteractiveStarted(a, Interaction::Move), &w),
            Some(Event::InteractiveStarted {
                id: policy_window(a),
                kind: contract::InteractiveKind::Move,
                pointer: Some(contract::Point { x: 0.0, y: 0.0 })
            })
        );
        assert_eq!(
            event(
                Change::InteractiveStarted(a, Interaction::Resize(corner)),
                &w
            ),
            Some(Event::InteractiveStarted {
                id: policy_window(a),
                kind: contract::InteractiveKind::Resize(contract::ResizeEdges {
                    top: false,
                    bottom: true,
                    left: true,
                    right: false
                }),
                pointer: Some(contract::Point { x: 0.0, y: 0.0 })
            })
        );
        assert_eq!(
            event(Change::Interactive(a, None), &w),
            Some(Event::WindowChanged {
                info: w.windows[0].clone(),
                reason: contract::ChangeReason::Interactive,
                snap_zone: None,
                overview: None,
            })
        );
        assert_eq!(
            event(Change::Interactive(a, Some(4)), &w),
            Some(Event::WindowChanged {
                info: w.windows[0].clone(),
                reason: contract::ChangeReason::Interactive,
                snap_zone: Some(contract::SnapZoneId(4)),
                overview: None,
            }),
            "the zone the drop snapped it to"
        );
    }

    /// m8-plan 3.3 (J-8444): an overview's send is told as the user's change of the window,
    /// with the mode that sent it (version 5's; `koke_policy::tier` leaves it out below).
    #[test]
    fn an_overview_s_send_is_told_as_the_user_s_change_with_its_mode() {
        let outputs = outputs();
        let (a, _) = ids();
        let w = world::<u32>(1, &snapshot(), outputs.iter(), None, Point::new(0.0, 0.0));
        assert_eq!(
            event(Change::OverviewSent(a, contract::OverviewModeId(3)), &w),
            Some(Event::WindowChanged {
                info: w.windows[0].clone(),
                reason: contract::ChangeReason::Interactive,
                snap_zone: None,
                overview: Some(contract::OverviewModeId(3)),
            })
        );
        let gone = WindowId::from_parts(5, 0);
        assert_eq!(
            event(Change::OverviewSent(gone, contract::OverviewModeId(3)), &w),
            None
        );
    }

    /// A binding's window action is the policy's command on the focused window.
    #[test]
    fn a_window_action_is_the_command_on_the_window() {
        let (a, _) = ids();
        let id = policy_window(a);
        let commands: Vec<Command> = [
            WindowAction::Close,
            WindowAction::Raise,
            WindowAction::Lower,
            WindowAction::SetState(WindowState::Maximized),
            WindowAction::SetMinimized(true),
        ]
        .into_iter()
        .map(|action| on_window(action, a))
        .collect();

        assert_eq!(
            commands,
            [
                Command::Close { id },
                Command::Raise { id },
                Command::Lower { id },
                Command::SetState {
                    id,
                    state: WindowState::Maximized,
                    transition: None
                },
                Command::SetMinimized {
                    id,
                    minimized: true,
                    transition: None
                },
            ]
        );
    }

    #[test]
    fn a_new_window_is_asked_about_with_what_its_client_said() {
        let (a, b) = ids();
        let new = NewWindow {
            facts: ClientFacts {
                app_id: "org.gnome.Nautilus".into(),
                title: "Files".into(),
                parent: Some(a),
                modal: true,
                above: false,
            },
            size: Some(Size::new(640.0, 480.0).expect("a valid size")),
            min_size: None,
            max_size: Some(Size::new(1000.0, 800.0).expect("a valid size")),
            requested: WindowMode::Fullscreen,
            toplevel_tag: ToplevelTag {
                tag: "main-window".into(),
                description: "The file manager".into(),
            },
        };

        let pointer = contract::Point { x: 3.0, y: 4.0 };
        let RequestKind::Manage { id, hints, pointer } = manage(b, &new, pointer) else {
            panic!("a manage request");
        };
        assert_eq!(pointer, Some(contract::Point { x: 3.0, y: 4.0 }));
        assert_eq!(id, policy_window(b));
        assert_eq!(hints.app_id, "org.gnome.Nautilus");
        assert_eq!(hints.title, "Files");
        assert_eq!(hints.parent, Some(policy_window(a)));
        assert_eq!(
            hints.size,
            Some(contract::Size {
                width: 640.0,
                height: 480.0
            })
        );
        assert_eq!(hints.min_size, None);
        assert_eq!(hints.max_size.map(|s| s.width), Some(1000.0));
        assert_eq!(hints.requested, WindowState::Fullscreen);
        assert!(hints.modal);
        assert_eq!(hints.toplevel_tag, "main-window");
        assert_eq!(hints.toplevel_description, "The file manager");

        let of_none = NewWindow {
            facts: ClientFacts {
                parent: None,
                ..new.facts.clone()
            },
            ..new.clone()
        };
        let pointer = contract::Point { x: 3.0, y: 4.0 };
        let RequestKind::Manage { hints, .. } = manage(b, &of_none, pointer) else {
            panic!("a manage request");
        };
        assert!(!hints.modal, "a hint that has no effect without a parent");
    }

    #[test]
    fn a_window_is_told_with_its_clients_tag_and_whether_it_is_modal() {
        let outputs = outputs();
        let (a, b) = ids();
        let mut told = snapshot();
        let said = ToplevelTag {
            tag: "settings".into(),
            description: "The settings".into(),
        };
        told.windows = [(a, None), (b, Some(a))]
            .into_iter()
            .map(|(id, parent)| {
                let mut view = view(id, grect(0.0, 0.0, 10.0, 10.0));
                view.facts.parent = parent;
                view.facts.modal = true;
                view.tag = "the policy's".into();
                view.toplevel_tag = said.clone();
                view
            })
            .collect();

        let w = world::<u32>(1, &told, outputs.iter(), None, Point::new(0.0, 0.0));

        let modal: Vec<bool> = w.windows.iter().map(|window| window.modal).collect();
        assert_eq!(
            modal,
            [false, true],
            "a modal window is a dialog of another"
        );
        for window in &w.windows {
            assert_eq!(window.tag, "the policy's");
            assert_eq!(window.toplevel_tag, said.tag);
            assert_eq!(window.toplevel_description, said.description);
        }
    }

    #[test]
    fn a_checked_reply_places_the_new_window() {
        let outputs = outputs();
        let w = world::<u32>(1, &snapshot(), outputs.iter(), None, Point::new(0.0, 0.0));
        let reply = ManageReply {
            x: 32.0,
            y: 64.0,
            size: Some(contract::Size {
                width: 800.0,
                height: 600.0,
            }),
            state: WindowState::Maximized,
            focus: false,
            decoration: DecorationMode::Server,
            open: None,
            group: None,
            tiled: koke_policy::contract::TiledEdges {
                left: true,
                ..koke_policy::contract::TiledEdges::NONE
            },
        };
        let checked = check::manage(reply, None, &w).expect("a fine reply");

        assert_eq!(
            placement(checked, &transition::NoDeclaredEffects),
            Ok(Placement {
                at: Point::new(32.0, 64.0),
                size: Some(Size::new(800.0, 600.0).expect("a valid size")),
                mode: WindowMode::Maximized,
                focus: false,
                decoration: crate::decor::Mode::Server,
                open: TransitionChoice::Configured,
                group: None,
                tiled: TiledEdges {
                    left: true,
                    ..TiledEdges::NONE
                },
            })
        );
    }

    #[test]
    fn commands_other_than_window_operations_are_effects_of_the_app() {
        let outputs = outputs();
        let w = world::<u32>(1, &snapshot(), outputs.iter(), None, Point::new(0.0, 0.0));
        let (a, _) = ids();
        let applied = |c: Command| {
            effects(
                check::command(c, &w).expect("a fine command"),
                &transition::NoDeclaredEffects,
            )
        };
        let pa = policy_window(a);
        assert_eq!(
            applied(Command::Close { id: pa }),
            Ok(vec![Effect::Close(a)])
        );
        assert_eq!(
            applied(Command::CancelInteractive { id: pa }),
            Ok(vec![Effect::CancelInteractive(a)])
        );
        assert_eq!(
            applied(Command::SetTiled {
                id: pa,
                edges: koke_policy::contract::TiledEdges {
                    top: true,
                    right: true,
                    ..koke_policy::contract::TiledEdges::NONE
                },
            }),
            Ok(vec![Effect::Tiled(
                a,
                TiledEdges {
                    top: true,
                    right: true,
                    ..TiledEdges::NONE
                }
            )])
        );
        assert_eq!(
            applied(Command::Spawn {
                argv: vec!["foot".into()]
            }),
            Ok(vec![Effect::Spawn(vec!["foot".into()])])
        );
        assert_eq!(
            applied(Command::SetBindings(Vec::new())),
            Ok(vec![Effect::SetBindings(Vec::new())])
        );
        assert_eq!(
            applied(Command::SetTag {
                id: pa,
                tag: "ws=1,0".into()
            }),
            Ok(vec![Effect::Tag(a, "ws=1,0".into())])
        );
    }

    /// Each reason the key router's table refuses a declaration for is the contract's.
    #[test]
    fn the_refused_declarations_are_told_with_their_reasons() {
        let refused = |spec: &str, reason: DeclareError| Refused {
            spec: spec.into(),
            reason,
        };
        let told = bindings_refused(&[
            refused("Mod+", BindingError::EmptyPart.into()),
            refused("Ctrl+Alt+F1", BindingRefused::Held(Tier::Emergency).into()),
            refused("Mod+Return", BindingRefused::Held(Tier::Config).into()),
            refused("Super+W", BindingRefused::Held(Tier::Policy).into()),
            refused("Zenkaku_Hankaku", BindingRefused::ImeKey.into()),
        ]);

        let Event::BindingsRefused(told) = told else {
            panic!("the refusals are one event: {told:?}");
        };
        assert_eq!(
            told.iter()
                .map(|r| (r.spec.as_str(), r.reason))
                .collect::<Vec<_>>(),
            [
                ("Mod+", BindingRefusal::Unreadable),
                ("Ctrl+Alt+F1", BindingRefusal::Emergency),
                ("Mod+Return", BindingRefusal::Configured),
                ("Super+W", BindingRefusal::Duplicate),
                ("Zenkaku_Hankaku", BindingRefusal::InputMethodKey),
            ]
        );
        assert_eq!(told[0].detail, BindingError::EmptyPart.to_string());
        assert_eq!(bindings_refused(&[]), Event::BindingsRefused(Vec::new()));
    }

    /// Positions and sizes that are exact in binary, so that a round trip is exact.
    fn eighths(range: std::ops::Range<i32>) -> impl Strategy<Value = f64> {
        range.prop_map(|n| f64::from(n) / 8.0)
    }

    fn mode() -> impl Strategy<Value = WindowMode> {
        prop_oneof![
            Just(WindowMode::Normal),
            Just(WindowMode::Maximized),
            Just(WindowMode::Fullscreen)
        ]
    }

    /// The command the policy sends for `op`.
    fn command_for(op: WmOp) -> Command {
        match op {
            WmOp::Place(id, r) => Command::Place {
                id: policy_window(id),
                rect: policy_rect(r),
                transition: None,
            },
            WmOp::Focus(Some(id)) => Command::Focus {
                id: policy_window(id),
            },
            WmOp::Focus(None) => unreachable!("the contract focuses windows"),
            WmOp::Raise(id) => Command::Raise {
                id: policy_window(id),
            },
            WmOp::Lower(id) => Command::Lower {
                id: policy_window(id),
            },
            WmOp::SetHidden(id, hidden) => Command::SetVisible {
                id: policy_window(id),
                visible: !hidden,
            },
            WmOp::SetMinimized(id, minimized) => Command::SetMinimized {
                id: policy_window(id),
                minimized,
                transition: None,
            },
            WmOp::SetMode(id, mode) => Command::SetState {
                id: policy_window(id),
                state: match mode {
                    WindowMode::Normal => WindowState::Normal,
                    WindowMode::Maximized => WindowState::Maximized,
                    WindowMode::Fullscreen => WindowState::Fullscreen,
                },
                transition: None,
            },
            WmOp::SetGroup(id, group) => Command::SetGroup {
                id: policy_window(id),
                group: group.map(|g| contract::GroupId(g.0)),
            },
            WmOp::ShowGroup(output, group) => Command::ActivateGroup {
                output: PolicyOutputId(output.0),
                group: contract::GroupId(group.expect("a group").0),
                transition: None,
            },
            WmOp::PlaceOn(..) | WmOp::ShowGroupOf(_) | WmOp::FocusFront(_) => {
                unreachable!("kokeWM's own")
            }
        }
    }

    proptest! {
        #[test]
        fn ids_and_rectangles_go_there_and_back(
            index in any::<u32>(),
            generation in any::<u32>(),
            x in eighths(-80_000..80_000),
            y in eighths(-80_000..80_000),
            w in eighths(0..80_000),
            h in eighths(0..80_000),
        ) {
            let id = WindowId::from_parts(index, generation);
            prop_assert_eq!(window(policy_window(id)), id);
            prop_assert_eq!(policy_window(id), PolicyWindowId { index, generation });

            let r = grect(x, y, w, h);
            prop_assert_eq!(rect(policy_rect(r)), Ok(r));
            prop_assert_eq!(
                policy_rect(r),
                contract::Rect { x, y, width: w, height: h }
            );
        }

        /// Every window operation the contract can ask for comes back from its command,
        /// through the check, as the same operation.
        #[test]
        fn window_operations_go_there_and_back(
            pick in 0..7usize,
            x in eighths(0..8_000),
            y in eighths(0..5_000),
            w in eighths(8..8_000),
            h in eighths(8..8_000),
            flag in any::<bool>(),
            mode in mode(),
        ) {
            let outputs = outputs();
            let world = world::<u32>(1, &snapshot(), outputs.iter(), None, Point::new(0.0, 0.0));
            let (a, _) = ids();
            let op = match pick {
                0 => WmOp::Place(a, grect(x, y, w, h)),
                1 => WmOp::Focus(Some(a)),
                2 => WmOp::Raise(a),
                3 => WmOp::Lower(a),
                4 => WmOp::SetHidden(a, flag),
                5 => WmOp::SetMinimized(a, flag),
                _ => WmOp::SetMode(a, mode),
            };
            let checked = check::command(command_for(op), &world).expect("a fine command");
            let ops = effects(checked, &transition::NoDeclaredEffects).map(|effects| {
                effects
                    .into_iter()
                    .filter(|e| !matches!(e, Effect::Transition(..)))
                    .collect::<Vec<_>>()
            });
            prop_assert_eq!(ops, Ok(vec![Effect::Wm(op)]));
        }
    }

    #[test]
    fn output_ids_are_the_tables() {
        let outputs = outputs();
        let w = world::<u32>(1, &snapshot(), outputs.iter(), None, Point::new(0.0, 0.0));
        let ids: Vec<PolicyOutputId> = w.outputs.iter().map(|o| o.id).collect();
        let table: Vec<PolicyOutputId> =
            outputs.iter().map(|(id, _)| PolicyOutputId(id.0)).collect();
        assert_eq!(ids, table);
    }

    /// The world shows the groups as the window manager keeps them: the declared ones, the
    /// group each output shows, each window's; titles and app ids are cut to the caps.
    #[test]
    fn the_world_shows_the_groups_and_cuts_long_texts() {
        let outputs = outputs();
        let (first, _) = output_ids();
        let mut snapshot = snapshot();
        snapshot.groups = vec![GroupSpec {
            id: GroupId(7),
            name: "seven".into(),
            head: None,
            cell: Some((1, 2)),
        }];
        snapshot.shown_groups = vec![(first, GroupId(7))];
        snapshot.windows[0].group = Some(GroupId(7));
        snapshot.windows[0].facts.title = "é".repeat(300);
        snapshot.windows[0].facts.app_id = "a".repeat(300);
        let w = world::<u32>(1, &snapshot, outputs.iter(), None, Point::new(0.0, 0.0));

        assert_eq!(
            w.groups,
            [contract::GroupDecl {
                id: contract::GroupId(7),
                name: "seven".into(),
                output: None,
                cell: Some(contract::GridCell { column: 1, row: 2 }),
            }]
        );
        assert_eq!(
            group_spec(w.groups[0].clone()),
            snapshot.groups[0],
            "there and back"
        );
        assert_eq!(w.outputs[0].active_group, Some(contract::GroupId(7)));
        assert_eq!(w.outputs[1].active_group, None);
        assert_eq!(w.windows[0].group, Some(contract::GroupId(7)));
        assert_eq!(w.windows[1].group, None);
        assert_eq!(w.windows[0].title.len(), 512, "256 two-byte characters");
        assert_eq!(w.windows[0].app_id.len(), 255);
    }

    /// The groups kokeWM moves after a batch are window operations.
    #[test]
    fn the_groups_moves_are_window_operations() {
        let (a, _) = ids();
        assert_eq!(
            group_move(koke_policy::groups::GroupMove::Window {
                id: policy_window(a),
                group: Some(contract::GroupId(3)),
            }),
            Effect::Wm(WmOp::SetGroup(a, Some(GroupId(3))))
        );
        assert_eq!(
            group_move(koke_policy::groups::GroupMove::Output {
                id: PolicyOutputId(4),
                group: None,
            }),
            Effect::Wm(WmOp::ShowGroup(OutputId(4), None))
        );
    }

    /// m4-stage2-freeze 7.3's first column: a command's transition goes before its change;
    /// absent or unspecified, kokeWM's configuration; NONE, at once; an effect with its
    /// parameters and curve, as declared.
    #[test]
    fn a_commands_transition_goes_before_its_change() {
        let outputs = outputs();
        let w = world::<u32>(1, &snapshot(), outputs.iter(), None, Point::new(0.0, 0.0));
        let (a, _) = ids();
        let minimize = |transition| {
            effects(
                check::command(
                    Command::SetMinimized {
                        id: policy_window(a),
                        minimized: true,
                        transition,
                    },
                    &w,
                )
                .expect("a fine command"),
                &transition::NoDeclaredEffects,
            )
            .expect("effects")
        };
        let spec = |effect, params| contract::AnimationSpec {
            effect,
            duration_ms: 500,
            curve: Some(contract::Curve::Bezier(contract::CubicBezier {
                x1: 0.25,
                y1: 0.1,
                x2: 0.25,
                y2: 1.0,
            })),
            params,
            user_effect: None,
        };
        let target = TransitionTarget::Minimize(a);
        let op = Effect::Wm(WmOp::SetMinimized(a, true));
        assert_eq!(
            minimize(None),
            [
                Effect::Transition(target, TransitionChoice::Configured),
                op.clone()
            ]
        );
        assert_eq!(
            minimize(Some(spec(contract::Effect::Unspecified, None))),
            [
                Effect::Transition(target, TransitionChoice::Configured),
                op.clone()
            ]
        );
        assert_eq!(
            minimize(Some(spec(contract::Effect::None, None))),
            [
                Effect::Transition(target, TransitionChoice::AtOnce),
                op.clone()
            ]
        );
        let squeeze =
            contract::EffectParams::Squeezimize(contract::SqueezimizeParams { target: None });
        assert_eq!(
            minimize(Some(spec(contract::Effect::Squeezimize, Some(squeeze)))),
            [
                Effect::Transition(
                    target,
                    TransitionChoice::Declared(Animation {
                        effect: AnimationEffect::Squeezimize { target: None },
                        duration: std::time::Duration::from_millis(500),
                        curve: AnimationCurve::Bezier {
                            x1: 0.25,
                            y1: 0.1,
                            x2: 0.25,
                            y2: 1.0
                        },
                    })
                ),
                op.clone()
            ]
        );
        assert_eq!(
            minimize(Some(spec(contract::Effect::Slide, None))),
            [Effect::Transition(target, TransitionChoice::Configured), op],
            "an effect that does not minimize is refused: not specified"
        );
    }

    /// The policy's snap zones as the geometry sees them: a zone that names a monitor is on
    /// its output alone.
    #[test]
    fn snap_zones_name_their_outputs() {
        use crate::wm::snap::{Edge, SnapTo, Zone};
        let outputs = outputs();
        let (_, second) = output_ids();
        let zone = |id, heads: Vec<contract::HeadIdentity>| contract::SnapZone {
            id: contract::SnapZoneId(id),
            outputs: heads,
            trigger: contract::SnapTrigger {
                edge: contract::SnapEdge::TopLeft,
                depth: 12.0,
                corner: 40.0,
                inner_edges: true,
            },
            result: contract::SnapResult::Rect(contract::FractionRect {
                x: 0.0,
                y: 0.0,
                width: 0.5,
                height: 0.5,
            }),
            transition: None,
        };
        let dp1 = contract::HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: "DP-1".into(),
        };
        let zones = super::snap_zones(&[zone(1, Vec::new()), zone(2, vec![dp1])], outputs.iter());
        let expected = |id, on| Zone {
            id,
            on,
            edge: Edge::TopLeft,
            depth: 12.0,
            corner: 40.0,
            inner_edges: true,
            to: SnapTo::Part {
                x: 0.0,
                y: 0.0,
                width: 0.5,
                height: 0.5,
            },
        };
        assert_eq!(zones, [expected(1, None), expected(2, Some(vec![second]))]);
    }
}
