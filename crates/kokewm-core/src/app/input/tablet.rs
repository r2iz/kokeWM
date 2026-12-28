// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing tablets on the desktop (ADR-043): each tool goes to the client under it that
//! takes tools itself (zwp_tablet_v2), and stands in for the pointer everywhere else.
//!
//! - A tool near a tablet **leads** the pointer: the pointer is where the tool is, so what
//!   follows the pointer (the hover, the panels, the modes) follows the tool. While a client
//!   has the tool itself, the pointer is on no client, and the tool's cursor shows.
//! - A client has the tool while it is over one of its surfaces and nothing else has the
//!   pointer: not on the lock, on kokeWM's own (a decoration, a mode, an agent's cover),
//!   during a grab (but the client's own popups') or while another client holds the pointer
//!   by a constraint.
//! - A touch (the tip, or a button) is the press of a pointer button (`pointer_button`) and
//!   takes a mouse's whole path: the focus and the raise, the moves and resizes, the effects,
//!   the agents' controls. A client that has the tool then gets the touch from the tool, and
//!   the pointer keeps `grab::ToolGrab` in its place, for the requests on a press. If kokeWM
//!   took the press, the client loses the tool. Where the pointer must not move or press (the
//!   client's popup grab or constraint, a second tool, a mouse's button held), the touch is
//!   **quiet**: the client's alone.
//! - The surface touched keeps the tool until every contact is up. If something takes the
//!   pointer from `ToolGrab` (a drag, a move), the client loses the tool, and the contact goes
//!   on as the pointer's.
//! - A mouse that moves or presses takes the lead back, unless the tool touches something.
//! - Smithay has no pads: their buttons, rings and strips are not delivered.

mod grab;
#[cfg(all(test, feature = "testkit"))]
mod tests;
mod tool;

use std::collections::{BTreeMap, HashMap};

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_time::Clock;
use smithay::backend::input::{
    AxisRelativeDirection, InputTime, TabletToolCapabilities, TabletToolDescriptor, TabletToolType,
};
use smithay::desktop::PopupPointerGrab;
use smithay::input::pointer::{ClickGrab, CursorImageStatus, Focus, GrabStartData};
use smithay::input::tablet::{Tablet, TabletDescriptor, TabletSeatHandler, TabletSeatTrait};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{SERIAL_COUNTER, Serial};

pub(super) use self::grab::ToolGrab;
use self::tool::{Down, Near, Place, Tool, axis_frame, send_contact, send_leave};
use super::aim::Aim;
use super::control::{self, Stage};
use super::mapping::{Laid, OwnScreen, Span, Why};
use super::report::PlaceReport;
use super::{Origin, State, TOOLS, micros, pointer, touch};
use crate::app::activation::PressKind;
use crate::app::client::{self, UserAction};
use crate::app::focus::{FocusTarget, Hit};
use crate::config::tablet::TabletConfig;
use crate::input::constraint::{Motion, RelativeMotion, onto_desktop};
use crate::input::tablet::{Contact, ToolAction, ToolAxes, ToolEvent, pointer_button, pressure_in};
use crate::input::{AxisFrame, AxisSource, DeviceId, DeviceInfo, InputEvent};
use crate::wm::Desk;

/// What tells a tool from the others: its descriptor, as [`identity`] makes it unique.
pub(super) type ToolId = TabletToolDescriptor;

/// The tablets plugged in, and the tools met on them.
#[derive(Default)]
pub(super) struct Tablets {
    plugged: BTreeMap<DeviceId, Plugged>,
    tools: HashMap<ToolId, Tool>,
    /// The tool that leads the pointer.
    leading: Option<ToolId>,
    /// An event of a tool is being handled.
    busy: bool,
}

struct Plugged {
    info: DeviceInfo,
    /// What the configuration says of it.
    settings: TabletConfig,
    /// Its monitor among those connected, should it have a picture under it.
    screen: OwnScreen,
    descriptor: TabletDescriptor,
    handle: Tablet,
}

impl Plugged {
    /// Whether it turns with the output it is on.
    fn is_display(&self) -> bool {
        let says = self.info.tablet.as_ref();
        (self.settings.display).unwrap_or_else(|| says.is_some_and(|tablet| tablet.display))
    }

    fn span<'a>(&self, state: &'a State) -> (Span<'a>, Why) {
        let screen = self.is_display().then_some(&self.screen);
        Span::of(state, &self.settings.output, screen)
    }
}

/// How the pointer goes where the tool is.
#[derive(Copy, Clone)]
enum Lead {
    /// The tool did it, on this desk.
    Moved(Motion, Desk),
    /// What is under a tool that did nothing changed.
    Looked,
}

impl Tablets {
    /// What each tool touches or holds down.
    pub(super) fn down(&self) -> impl Iterator<Item = (&ToolId, Contact)> {
        let near = self
            .tools
            .iter()
            .filter_map(|(id, tool)| Some((id, tool.near.as_ref()?)));
        near.flat_map(|(id, near)| near.down.iter().map(move |down| (id, down.contact)))
    }

    fn near(&self, tool: &ToolId) -> Option<&Near> {
        self.tools.get(tool)?.near.as_ref()
    }

    fn near_mut(&mut self, tool: &ToolId) -> Option<&mut Near> {
        self.tools.get_mut(tool)?.near.as_mut()
    }

    /// `tool` came down on its tablet as that lies.
    fn worked(&mut self, tool: &ToolId) {
        let Some(near) = self.tools.get(tool).and_then(|tool| tool.near.as_ref()) else {
            return;
        };
        let on = near
            .laid
            .as_ref()
            .and_then(|laid| laid.connector.as_deref());
        if let Some(tablet) = self.plugged.get_mut(&near.tablet) {
            tablet.screen.worked(on);
        }
    }

    fn leads(&self, tool: &ToolId) -> bool {
        self.leading.as_ref() == Some(tool)
    }

    /// Whether a tool but `tool` touches something.
    fn another_touches(&self, tool: &ToolId) -> bool {
        self.tools.iter().any(|(id, other)| {
            id != tool
                && other
                    .near
                    .as_ref()
                    .is_some_and(|near| !near.down.is_empty())
        })
    }

    /// Whether a tool touches something.
    pub(super) fn touches(&self) -> bool {
        self.tools
            .values()
            .any(|tool| tool.near.as_ref().is_some_and(|near| !near.down.is_empty()))
    }

    /// The surface of the client that has the tool that leads the pointer.
    pub(super) fn client(&self) -> Option<&WlSurface> {
        self.near(self.leading.as_ref()?)?.surface()
    }

    /// Whether the client that has the leading tool holds it by a touch.
    pub(super) fn held_by_client(&self) -> bool {
        self.leading
            .as_ref()
            .and_then(|tool| self.near(tool))
            .is_some_and(|near| near.client.is_some() && !near.down.is_empty())
    }
}

/// Tablet `info` was plugged in, if it is one.
pub(super) fn plugged(state: &mut State, info: &DeviceInfo) {
    let Some(tablet) = &info.tablet else {
        return;
    };
    unplugged(state, info.id);
    let descriptor = TabletDescriptor {
        name: info.name.to_string(),
        usb_id: info.usb_id,
        syspath: tablet.syspath.clone(),
    };
    // Smithay knows a tablet by its descriptor alone: two alike are one to the clients.
    let alike = state
        .input
        .tablets
        .plugged
        .values()
        .find(|plugged| plugged.descriptor == descriptor)
        .map(|plugged| plugged.handle.clone());
    let handle = alike.unwrap_or_else(|| {
        let seat = state.seat.seat.tablet_seat();
        seat.add_wp_tablet(&state.display, &descriptor)
    });
    let plugged = Plugged {
        info: info.clone(),
        settings: state.config().input.tablet_settings(info),
        screen: OwnScreen::of_tablet(state, info),
        descriptor,
        handle,
    };
    state.input.tablets.plugged.insert(info.id, plugged);
}

/// Sets each tablet that nothing touches as the configuration says now: whether that was
/// every one.
pub(super) fn follow_config(state: &mut State) -> bool {
    let mut plugged = std::mem::take(&mut state.input.tablets.plugged);
    let mut every = true;
    for (id, tablet) in &mut plugged {
        if state.is_touched(*id) {
            every = false;
        } else {
            tablet.settings = state.config().input.tablet_settings(&tablet.info);
        }
    }
    state.input.tablets.plugged = plugged;
    every
}

/// The connected monitors changed: a tablet may have found its own, or lost it.
pub(super) fn monitors_changed(state: &mut State) {
    let mut plugged = std::mem::take(&mut state.input.tablets.plugged);
    for tablet in plugged.values_mut() {
        tablet.screen.look(state, &tablet.info);
        if tablet.is_display() {
            let output = &tablet.settings.output;
            tablet.screen.tell_doubt(&tablet.info, output);
        }
    }
    state.input.tablets.plugged = plugged;
}

/// Device `id` went: if it is a tablet, so do its tools that were used on no other.
pub(super) fn unplugged(state: &mut State, id: DeviceId) {
    if !state.input.tablets.plugged.contains_key(&id) {
        return;
    }
    let time_us = micros(state.clock.now());
    let used: Vec<ToolId> = state
        .input
        .tablets
        .tools
        .iter()
        .filter(|(_, tool)| tool.used_on.contains(&id))
        .map(|(tool, _)| tool.clone())
        .collect();
    let seat = state.seat.seat.tablet_seat();
    for tool in used {
        if state
            .input
            .tablets
            .near(&tool)
            .is_some_and(|n| n.tablet == id)
        {
            goes(state, &tool, Presses::TakenBack, time_us);
        }
        let tools = &mut state.input.tablets.tools;
        let over = tools.get_mut(&tool).is_some_and(|tool| {
            tool.used_on.remove(&id);
            tool.used_on.is_empty()
        });
        if over {
            tools.remove(&tool);
            seat.remove_tool(&tool);
        }
    }
    let plugged = &mut state.input.tablets.plugged;
    if let Some(gone) = plugged.remove(&id)
        && plugged.values().all(|p| p.descriptor != gone.descriptor)
    {
        seat.remove_tablet(&gone.descriptor);
    }
    state.settle_pointer();
}

/// Handles `event`: see the module documentation. An event of a tool that is not near its
/// tablet brings it there first.
pub(super) fn handle(state: &mut State, event: &ToolEvent, stage: Stage) {
    if !state.input.tablets.plugged.contains_key(&event.tablet) {
        tracing::debug!(id = event.tablet.0, "dropping a tool's event on no tablet");
        return;
    }
    // A press may let held events of a tool go on within this one.
    let outer = std::mem::replace(&mut state.input.tablets.busy, true);
    step(state, event, stage);
    state.input.tablets.busy = outer;
    if !outer {
        state.settle_pointer();
    }
}

/// What the press of `event` is for now: none if it is for whatever the tool is on when it comes,
/// as it moves the pointer from where that is.
pub(super) fn aim(state: &State, event: &ToolEvent) -> Option<Aim> {
    let tool = identity(&event.tool, event.tablet);
    if moves_as_a_mouse(state, &tool, event.tablet) {
        return None;
    }
    let laid = laid(state, event.tablet)?;
    let tablet = state.input.tablets.plugged.get(&event.tablet)?;
    let at = laid.place(state, event.at);
    Some(match at.filter(|_| tablet.is_display()) {
        Some(at) => Aim::at(state, laid, at),
        None => Aim::unseen(laid),
    })
}

fn step(state: &mut State, event: &ToolEvent, stage: Stage) {
    let time_us = event.time_us;
    let tool = identity(&event.tool, event.tablet);
    let near = state.input.tablets.near(&tool).map(|near| near.tablet);
    if event.action == ToolAction::ProximityOut {
        if near == Some(event.tablet) {
            goes(state, &tool, Presses::GoUp, time_us);
        }
        return;
    }
    if near != Some(event.tablet) {
        goes(state, &tool, Presses::TakenBack, time_us);
        comes(state, &tool, event.tablet);
    }
    check_hold(state, &tool, time_us);
    let stranded = is_stranded(state, &tool);
    if !stranded {
        moved(state, &tool, event);
    }
    match event.action.contact() {
        Some((contact, true)) if !stranded => press(state, &tool, contact, stage, time_us),
        Some((contact, false)) => release(state, &tool, contact, stage, time_us),
        _ => {}
    }
    framed(state, &tool, time_us);
}

/// `tool` with what tells it from the others: without a serial, each tablet has its own
/// (libinput gives it one per tablet as well). Smithay knows a tool by its descriptor alone,
/// and tells the clients of the capabilities it knows, not of these bits.
pub(super) fn identity(tool: &TabletToolDescriptor, tablet: DeviceId) -> ToolId {
    let mut tool = tool.clone();
    if tool.hardware_serial == 0 {
        let own = u32::try_from(tablet.0 & 0x00ff_ffff).unwrap_or_default() << 8;
        let bits = tool.capabilities.bits() | own;
        tool.capabilities = TabletToolCapabilities::from_bits_retain(bits);
    }
    tool
}

/// `tool` comes near `tablet`; the clients are told of a tool kokeWM did not know.
fn comes(state: &mut State, tool: &ToolId, tablet: DeviceId) {
    if !state.input.tablets.tools.contains_key(tool) {
        let display = state.display.clone();
        let seat = state.seat.seat.tablet_seat();
        let handle = seat.add_wp_tool(state, &display, tool);
        let known = Tool {
            handle,
            used_on: Default::default(),
            near: None,
        };
        state.input.tablets.tools.insert(tool.clone(), known);
    }
    let laid = laid(state, tablet);
    if let Some(known) = state.input.tablets.tools.get_mut(tool) {
        known.used_on.insert(tablet);
        known.near = Some(Near {
            laid: laid.clone(),
            ..Near::new(tablet)
        });
    }
    let display = state.input.tablets.plugged.get(&tablet);
    if let Some(laid) = laid.filter(|_| display.is_some_and(Plugged::is_display)) {
        touch::pen_comes(state, laid.connector.as_deref());
    }
}

/// Whether a tool is near a display that shows output `connector`, or that may show any.
pub(super) fn pen_is_near(state: &State, connector: Option<&str>) -> bool {
    let tablets = &state.input.tablets;
    let mut near = tablets.tools.values().filter_map(|tool| tool.near.as_ref());
    near.any(|near| {
        let tablet = tablets.plugged.get(&near.tablet);
        tablet
            .filter(|tablet| tablet.is_display())
            .is_some_and(|tablet| {
                // While it touches, the tablet stays where it was.
                let touches = near.laid.as_ref().filter(|_| !near.down.is_empty());
                let on = match touches {
                    Some(laid) => laid.connector.as_deref(),
                    None => tablet.span(state).0.connector(),
                };
                touch::same_output(on, connector)
            })
    })
}

/// What becomes of the presses of a tool that goes.
#[derive(Copy, Clone, PartialEq, Eq)]
enum Presses {
    /// They go up where the tool was.
    GoUp,
    /// Nobody lifted the tool: they click, drop and choose nothing.
    TakenBack,
}

/// `tool` goes from its tablet, if it is near one, and what it holds down with it.
fn goes(state: &mut State, tool: &ToolId, presses: Presses, time_us: u64) {
    leaves_client(state, tool, time_us);
    let tablets = &mut state.input.tablets;
    let Some(near) = tablets.tools.get_mut(tool).and_then(|t| t.near.take()) else {
        return;
    };
    if tablets.leads(tool) {
        tablets.leading = None;
    }
    for button in near.down.iter().filter_map(|down| down.button) {
        match presses {
            Presses::GoUp => pointer_press(state, button, false, Stage::Dispatch, time_us),
            Presses::TakenBack if control::forget_button(state, TOOLS, button) => {}
            Presses::TakenBack => pointer::take_back(state, TOOLS, button, time_us),
        }
    }
    state.mark_pointer_stale();
}

/// Whether the output that `tool` is on went.
fn is_off(state: &State, tool: &ToolId) -> bool {
    let near = state.input.tablets.near(tool);
    near.is_some_and(|near| state.outputs.still(near.desk) != near.desk)
}

/// Whether `tool` touches something on an output that went: until it is lifted it does nothing
/// more, on whatever came in the place of that (ADR-051).
fn is_stranded(state: &State, tool: &ToolId) -> bool {
    let near = state.input.tablets.near(tool);
    near.is_some_and(|near| !near.down.is_empty()) && is_off(state, tool)
}

/// Takes in where `tool` is and its axes: the client under it, or the pointer, follows.
fn moved(state: &mut State, tool: &ToolId, event: &ToolEvent) {
    let time_us = event.time_us;
    let free = |near: &Near| near.down.is_empty() || near.laid.is_none();
    if state.input.tablets.near(tool).is_some_and(free) {
        let laid = laid(state, event.tablet);
        if let Some(near) = state.input.tablets.near_mut(tool) {
            near.laid = laid;
        }
    }
    let relative = moves_as_a_mouse(state, tool, event.tablet);
    // Where the pointer may not go along, a client's tool moves on by itself.
    let alone = state.pointer_constrained() || held_by_another(state, tool);
    let pressures = settings(state, event.tablet).map(|settings| settings.pressure_range);
    let here = (state.pointer_location(), state.pointer_desk());
    let off = is_off(state, tool);
    let leads = state.input.tablets.leads(tool);
    let by = |x: f64, y: f64| {
        let delta = Point::new(x, y);
        let unaccel = delta;
        RelativeMotion { delta, unaccel }
    };
    let Some(near) = state.input.tablets.near(tool) else {
        return;
    };
    let Some((laid, on)) = near.laid.as_ref().map(|laid| (laid.space, laid.desk)) else {
        return;
    };
    let before = near.at.filter(|_| !off).map(|at| (at, near.desk));
    let [dx, dy] = laid.direction(event.delta);
    let aimed = if !relative {
        (laid.place(event.at)).map(|to| (to, Motion::To(to), on))
    } else if dx.is_finite() && dy.is_finite() {
        let own = leads || (near.client.is_some() && (alone || !near.down.is_empty()));
        let from = before.filter(|_| own).unwrap_or(here);
        let to = Point::new(from.0.x() + dx, from.0.y() + dy);
        let motion = Motion::By(by(dx, dy));
        Some((to, motion, state.desk_for(from, motion)))
    } else {
        None
    };
    let mut axes = event.axes.sane();
    if let Some(range) = pressures {
        axes.pressure = axes.pressure.map(|raw| pressure_in(raw, range));
    }
    let axes = laid.turned(axes);
    let to = aimed.and_then(|(to, _, desk)| Some((onto_desktop(to, &state.areas_of(desk))?, desk)));
    let Some(near) = state.input.tablets.near_mut(tool) else {
        return;
    };
    near.axes = axes;
    let Some((at, desk)) = to.or(before) else {
        return;
    };
    (near.at, near.desk) = (Some(at), desk);
    let before = before.map(|(at, _)| at);

    let place = place(state, tool, at);
    let on = state.input.tablets.near(tool).and_then(Near::surface);
    let acts = event.presses() || event.wheel != (0.0, 0);
    let emulates = place.is_none();
    // A client hears how a mouse moves at the desktop's edge too.
    let pushes = emulates && relative && to.is_some() && (dx, dy) != (0.0, 0.0);
    let follows = before != Some(at)
        || on != place.as_ref().map(|(surface, _)| surface)
        || (acts && !(leads && here == (at, desk)))
        || pushes;
    if let Some(before) = before
        && follows
        && emulates
        && !relative
        && state.pointer_constrained()
    {
        // A client that locked the pointer hears of its movements alone.
        let motion = Motion::Relative(by(at.x() - before.x(), at.y() - before.y()));
        lead_pointer(state, tool, Lead::Moved(motion, desk), time_us);
    }
    let motion = if emulates && relative {
        Motion::By(by(dx, dy))
    } else {
        Motion::To(at)
    };
    let lead = follows.then_some(Lead::Moved(motion, desk));
    goes_on(state, tool, place, lead, time_us);
    if emulates && relative && state.input.tablets.leads(tool) {
        // As far as a constraint let it.
        let (here, desk) = (state.pointer_location(), state.pointer_desk());
        if let Some(near) = state.input.tablets.near_mut(tool) {
            (near.at, near.desk) = (Some(here), desk);
        }
    }
    if event.wheel != (0.0, 0) {
        wheel(state, tool, event);
    }
}

/// What the configuration says of `tablet`, while it is plugged in.
fn settings(state: &State, tablet: DeviceId) -> Option<&TabletConfig> {
    let plugged = state.input.tablets.plugged.get(&tablet)?;
    Some(&plugged.settings)
}

/// Whether `tool` moves the pointer by its way, not to where it is on `tablet`.
fn moves_as_a_mouse(state: &State, tool: &ToolId, tablet: DeviceId) -> bool {
    let relative = settings(state, tablet).and_then(|settings| settings.relative);
    relative.unwrap_or(matches!(
        tool.tool_type,
        TabletToolType::Mouse | TabletToolType::Lens
    ))
}

/// Puts `tool` on the surface of `place`, or on no client, and leads the pointer there.
fn goes_on(
    state: &mut State,
    tool: &ToolId,
    place: Option<Place>,
    lead: Option<Lead>,
    time_us: u64,
) {
    let on = state.input.tablets.near(tool).and_then(Near::surface);
    let stays = on.is_some() && on == place.as_ref().map(|(surface, _)| surface);
    if !stays && leaves_client(state, tool, time_us) {
        keep_held(state, tool);
    }
    let Some((surface, origin)) = place else {
        if let Some(lead) = lead {
            lead_pointer(state, tool, lead, time_us);
        }
        return;
    };
    if !stays || (lead.is_some() && !state.input.tablets.leads(tool)) {
        state.agent_before_user_enter(&surface);
    }
    if !stays
        && let Some(near) = state.input.tablets.near_mut(tool)
        && let Some(at) = near.at
    {
        near.enter((surface, origin), at);
    }
    // The pointer leaves what it was on before the tool comes there.
    if let Some(lead) = lead {
        lead_pointer(state, tool, lead, time_us);
    }
    let tablets = &mut state.input.tablets;
    let Some(known) = tablets.tools.get_mut(tool) else {
        return;
    };
    let handle = known.handle.clone();
    let Some(near) = &mut known.near else {
        return;
    };
    let (Some(at), Some(client)) = (near.at, &mut near.client) else {
        return;
    };
    if stays {
        let motion = client
            .moves(at, origin)
            .then(|| (client.focus(), client.moving(time_us)));
        let axes = client.changes(near.axes).map(axis_frame);
        if let Some((focus, event)) = motion {
            handle.motion(state, Some(focus), &event);
        }
        if let Some(axes) = axes {
            handle.axis(state, axes);
        }
    } else if let Some(tablet) = tablets.plugged.get(&near.tablet) {
        let tablet = tablet.handle.clone();
        let (focus, event) = (client.focus(), client.entering(time_us));
        handle.proximity_in(state, Some(focus), tablet, &event);
    }
}

/// Whether something else of the user's holds the pointer: another tool's touch, a finger, or a
/// button of a mouse. The first to hold it does. A remote pointer's button keeps no tool away, as it
/// keeps no mouse: the user can always reach an agent's controls.
fn held_by_another(state: &State, tool: &ToolId) -> bool {
    let tablets = &state.input.tablets;
    let holds =
        tablets.leads(tool) && (tablets.near(tool)).is_some_and(|near| !near.down.is_empty());
    let mut buttons = state.input.button_sources.iter();
    !holds
        && (tablets.another_touches(tool)
            || buttons.any(|&(source, _)| source.is_none())
            || state.input.touches.hold_pointer())
}

/// Moves the pointer with `tool`: it leads from now on. It does not while something else
/// holds the pointer, nor while its own client does by a constraint.
fn lead_pointer(state: &mut State, tool: &ToolId, lead: Lead, time_us: u64) {
    let near = state.input.tablets.near(tool);
    let (native, lost) = near.map_or((false, false), |near| (near.client.is_some(), near.lost));
    if lost || held_by_another(state, tool) {
        return;
    }
    if native && state.pointer_constrained() {
        if state.input.tablets.leads(tool) {
            state.input.tablets.leading = None;
        }
        show_cursor(state);
        return;
    }
    touch::gives_lead(state);
    state.input.tablets.leading = Some(tool.clone());
    show_cursor(state);
    match lead {
        Lead::Moved(motion, desk) => {
            pointer::moved(Origin::Backend, state, (motion, desk), time_us);
        }
        Lead::Looked => state.repoint(),
    }
}

/// The wheel of `tool` turned: kokeWM's (as a mouse's with the keys that zoom), else its
/// client's, or the pointer's scroll.
fn wheel(state: &mut State, tool: &ToolId, event: &ToolEvent) {
    let leads = state.input.tablets.leads(tool);
    let frame = AxisFrame {
        source: AxisSource::Wheel,
        relative_direction: [AxisRelativeDirection::Identical; 2],
        value: [0.0, event.wheel.0],
        v120: [0, event.wheel_v120()],
        stop: [false; 2],
        time_us: event.time_us,
    };
    let Some(known) = state.input.tablets.tools.get(tool) else {
        return;
    };
    if known
        .near
        .as_ref()
        .is_some_and(|near| near.client.is_some())
    {
        let handle = known.handle.clone();
        if !(leads && pointer::takes_wheel(state, &frame)) {
            let mut turned = axis_frame(ToolAxes::default());
            turned.wheel = Some(event.wheel);
            handle.axis(state, turned);
        }
        return;
    }
    if !leads {
        return;
    }
    let scroll = InputEvent::PointerAxis(frame);
    if !control::intercept(state, &scroll, Origin::Backend, Stage::Dispatch) {
        pointer::axis(state, frame);
    }
}

/// `tool` touches `contact` where it is: a press of the pointer, and its client's.
fn press(state: &mut State, tool: &ToolId, contact: Contact, stage: Stage, time_us: u64) {
    let another = held_by_another(state, tool);
    let native = (state.input.tablets.near(tool)).is_some_and(|near| near.client.is_some());
    let owned = native && (state.popup_grab_focus().is_some() || state.pointer_constrained());
    let pen = (state.input.tablets.near(tool))
        .and_then(|near| settings(state, near.tablet))
        .map_or([None; 3], TabletConfig::pen_buttons);
    let first = state.input.buttons.is_empty();
    // A stroke begun with a button that presses nothing is its surface's wherever it is: what
    // else is there is not touched.
    let strays = native && first && strays(state, tool);
    let input = &mut state.input;
    let Some(near) = input.tablets.near_mut(tool) else {
        return;
    };
    if near.at.is_none() || near.down.iter().any(|down| down.contact == contact) {
        return;
    }
    let button = pointer_button(contact, &pen).filter(|&button| {
        // A button two contacts stand for is the first one's.
        let held = input.button_sources.contains(&(TOOLS, button));
        !(another || owned || strays || near.lost || held)
    });
    near.down.push(Down { contact, button });
    input.tablets.worked(tool);
    if let Some(button) = button {
        pointer_press(state, button, true, stage, time_us);
    } else if native && !another && first && !strays {
        focus_there(state, tool);
    }

    let Some(known) = state.input.tablets.tools.get(tool) else {
        return;
    };
    let Some(client) = known.near.as_ref().and_then(|near| near.client.as_ref()) else {
        return;
    };
    let (handle, focus) = (known.handle.clone(), client.focus());
    let serial = SERIAL_COUNTER.next_serial();
    if let Some(button) = button {
        let clicks = state
            .seat
            .pointer
            .with_grab(|_, grab| grab.is::<ClickGrab<State>>());
        if clicks == Some(true) {
            stand(state, tool, Some(focus.clone()), button, serial);
        } else if first {
            // kokeWM took the press.
            leaves_client(state, tool, time_us);
            return;
        }
    }
    client::note_user_action(&focus.0, UserAction::ButtonPress, serial);
    let at = state.pointer_location();
    state.activation_pressed(Some(&focus.0), serial, PressKind::Pointer, at);
    send_contact(state, &handle, contact, true, serial, time_us);
}

/// What `near`, a tool, is on.
fn hit(state: &State, near: &Near) -> Option<Hit<WlSurface>> {
    state.hit_on(near.desk, near.at?)
}

/// Whether `tool` touches a surface already, and is off it.
fn strays(state: &State, tool: &ToolId) -> bool {
    let near = state.input.tablets.near(tool);
    let Some(near) = near.filter(|near| !near.down.is_empty()) else {
        return false;
    };
    let hit = hit(state, near);
    let on = hit.as_ref().and_then(Hit::pointer_focus);
    let has = near.client.as_ref().map(|client| &client.surface);
    on.map(|(surface, _)| surface) != has
}

/// Focuses and raises what is under `tool`, as a first press of the pointer does, for a
/// touch the pointer does not get.
fn focus_there(state: &mut State, tool: &ToolId) {
    let near = state.input.tablets.near(tool);
    let hit = near.and_then(|near| hit(state, near));
    state.layers_pressed(hit.as_ref());
    if let Some(window) = hit.and_then(pointer::window_of) {
        state.focus_and_raise(window);
    }
}

/// `tool` no longer touches `contact`.
fn release(state: &mut State, tool: &ToolId, contact: Contact, stage: Stage, time_us: u64) {
    let Some(known) = state.input.tablets.tools.get_mut(tool) else {
        return;
    };
    let handle = known.handle.clone();
    let Some(near) = &mut known.near else {
        return;
    };
    let Some(i) = near.down.iter().position(|down| down.contact == contact) else {
        return;
    };
    let Down { button, .. } = near.down.remove(i);
    if let Some(client) = &mut near.client {
        if contact == Contact::Tip {
            client.lifted();
        }
        let serial = SERIAL_COUNTER.next_serial();
        send_contact(state, &handle, contact, false, serial, time_us);
        // The client has the whole release before what it does to the pointer.
        framed(state, tool, time_us);
    }
    if let Some(button) = button {
        pointer_press(state, button, false, stage, time_us);
    }
    if let Some(near) = state.input.tablets.near_mut(tool)
        && near.down.is_empty()
    {
        (near.stands, near.lost) = (false, false);
        state.mark_pointer_stale();
    }
}

/// Ends the events sent to the client that has `tool`, if there are any.
fn framed(state: &mut State, tool: &ToolId, time_us: u64) {
    if let Some(known) = state.input.tablets.tools.get(tool)
        && known
            .near
            .as_ref()
            .is_some_and(|near| near.client.is_some())
    {
        let handle = known.handle.clone();
        handle.frame(state, InputTime::from_micros(time_us));
    }
}

/// A press or release of `button` as a mouse's: an agent's controls may take it first.
fn pointer_press(state: &mut State, button: u32, pressed: bool, stage: Stage, time_us: u64) {
    if !control::takes_button(state, TOOLS, button, pressed, stage) {
        pointer::button(state, TOOLS, button, pressed, time_us);
    }
}

/// The pointer's grab stands for the press of `tool` on `focus`, which its client gets as
/// `serial`.
fn stand(
    state: &mut State,
    tool: &ToolId,
    focus: Option<tool::Focus>,
    button: u32,
    serial: Serial,
) {
    let pointer = state.seat.pointer.clone();
    let start = GrabStartData {
        focus,
        button,
        location: pointer.current_location(),
    };
    pointer.set_grab(state, ToolGrab { start }, serial, Focus::Keep);
    if let Some(near) = state.input.tablets.near_mut(tool) {
        near.stands = true;
    }
}

/// Takes `tool` from its client if something took the pointer from the grab that stands for
/// its press: a drag, a move or resize, a mode. The client's own popup grab does not.
fn check_hold(state: &mut State, tool: &ToolId, time_us: u64) {
    if !state
        .input
        .tablets
        .near(tool)
        .is_some_and(|near| near.stands)
    {
        return;
    }
    let ours = state
        .seat
        .pointer
        .with_grab(|_, grab| grab.is::<ToolGrab>() || grab.is::<PopupPointerGrab<State>>());
    if ours == Some(false) {
        leaves_client(state, tool, time_us);
    }
}

/// Takes `tool` from the client that has it: whether one did.
fn leaves_client(state: &mut State, tool: &ToolId, time_us: u64) -> bool {
    let Some(known) = state.input.tablets.tools.get_mut(tool) else {
        return false;
    };
    let handle = known.handle.clone();
    let Some(near) = &mut known.near else {
        return false;
    };
    if near.client.take().is_none() {
        return false;
    }
    near.stands = false;
    send_leave(state, &handle, time_us);
    show_cursor(state);
    true
}

/// The surface `tool` touched is gone, and with it the grab that stood for the press: the
/// rest of the stroke is no other client's.
fn keep_held(state: &mut State, tool: &ToolId) {
    let input = &mut state.input;
    let Some(near) = input.tablets.near_mut(tool) else {
        return;
    };
    // A press that an agent's controls took holds nothing on the pointer.
    let mut held = near.down.iter().filter_map(|down| down.button);
    let held = held.find(|&button| input.button_sources.contains(&(TOOLS, button)));
    near.lost = !near.down.is_empty();
    // Smithay drops the grab of a surface that died at the pointer's next motion, and gives
    // that motion to what is below.
    let lapsed = state.seat.pointer.with_grab(|_, grab| {
        let focus = grab.start_data().focus.as_ref();
        focus.is_some_and(|(surface, _)| !surface.is_alive())
    });
    if let Some(button) = held
        && lapsed.unwrap_or(true)
    {
        stand(state, tool, None, button, SERIAL_COUNTER.next_serial());
    }
}

/// Shows the cursor of the tool that leads the pointer, if a client has the tool.
fn show_cursor(state: &mut State) {
    let tablets = &state.input.tablets;
    let image = tablets
        .leading
        .as_ref()
        .and_then(|tool| tablets.near(tool)?.client.as_ref())
        .map(|client| client.image.clone());
    state.tool_cursor(image);
}

impl TabletSeatHandler for State {
    type ToolFocus = WlSurface;

    /// The client that has `tool` asked for its cursor (`zwp_tablet_tool_v2.set_cursor`, or
    /// cursor-shape-v1's device of the tool).
    fn tablet_tool_image(&mut self, tool: &ToolId, image: CursorImageStatus) {
        let near = self.input.tablets.near_mut(tool);
        if let Some(client) = near.and_then(|near| near.client.as_mut()) {
            client.image = image;
            show_cursor(self);
            // The same surface may have another hotspot.
            self.redraw_scene();
        }
    }
}

/// A mouse is used: it leads the pointer again, unless a tool touches something.
pub(super) fn mouse_used(state: &mut State) {
    let native = state.input.tablets.client().is_some();
    if gives_lead(state) && native {
        state.refresh_pointer();
    }
}

/// The tool that leads the pointer no longer does (until it moves), unless it touches
/// something: whether one did.
pub(super) fn gives_lead(state: &mut State) -> bool {
    let tablets = &mut state.input.tablets;
    let mut near = tablets.tools.values().filter_map(|tool| tool.near.as_ref());
    let strokes = near.any(|near| !near.down.is_empty() && !near.lost);
    if strokes || tablets.leading.take().is_none() {
        return false;
    }
    show_cursor(state);
    true
}

/// Takes every tool from its client: something else is about to own the pointer.
pub(super) fn leave_clients(state: &mut State) {
    let time_us = micros(state.clock.now());
    for tool in tools(state) {
        leaves_client(state, &tool, time_us);
    }
}

/// Takes back what every tool touches, and forgets where it is: nobody may tell when it goes
/// (the session pauses, the machine sleeps).
pub(super) fn forget(state: &mut State) {
    let time_us = micros(state.clock.now());
    for tool in tools(state) {
        goes(state, &tool, Presses::TakenBack, time_us);
    }
    state.settle_pointer();
}

/// Whether `event`, before which no motion waits, is a touch of an agent's panel or its end:
/// it does not wait for the policy's answer, as a mouse's does not (`control::intercept`).
pub(super) fn touches_panel(state: &State, event: &ToolEvent) -> bool {
    let Some((contact, pressed)) = event.action.contact() else {
        return false;
    };
    if state.session_locked()
        || !state.agent_pointer_checks()
        || state.input.held.pointer_motion_pending()
    {
        return false;
    }
    let tool = identity(&event.tool, event.tablet);
    let leads = state.input.tablets.leads(&tool);
    let Some(near) = state.input.tablets.near(&tool).filter(|_| leads) else {
        return false;
    };
    if pressed {
        let at = if moves_as_a_mouse(state, &tool, event.tablet) {
            Some(state.pointer_location())
        } else {
            (near.laid.as_ref()).and_then(|laid| laid.space.place(event.at))
        };
        near.down.is_empty() && at.is_some_and(|at| state.pointer_over_panel(at))
    } else {
        let mut down = near.down.iter().filter(|down| down.contact == contact);
        down.any(|down| {
            down.button
                .is_some_and(|button| state.input.control.captures(TOOLS, button))
        })
    }
}

fn tools(state: &State) -> Vec<ToolId> {
    state.input.tablets.tools.keys().cloned().collect()
}

impl State {
    /// The virtual output of `desk` moved, and what was on it is where `goes` says: so are the
    /// tools on it.
    pub(in crate::app) fn tools_go_along(
        &mut self,
        desk: Desk,
        goes: impl Fn(Rect<f64, GlobalLogical>) -> Point<f64, GlobalLogical>,
    ) {
        let pixel = |at| Size::new(1.0, 1.0).and_then(|size| Rect::new(at, size));
        let tools = self.input.tablets.tools.values_mut();
        let near = tools.filter_map(|tool| tool.near.as_mut());
        for near in near.filter(|near| near.desk == desk) {
            near.at = near.at.map(|at| pixel(at).map_or(at, &goes));
        }
    }
}

/// What is under the tool that leads the pointer may have changed: whether the tool took
/// the pointer there, or keeps it.
pub(super) fn refresh(state: &mut State) -> bool {
    let tablets = &state.input.tablets;
    let Some(tool) = tablets.leading.clone() else {
        return false;
    };
    if tablets.busy {
        // Its event goes on: `handle` looks again at its end.
        let near = tablets.near(&tool);
        let takes = tablets.client().is_some()
            || near.is_some_and(|near| near.lost)
            || (near.and_then(|near| near.at)).is_some_and(|at| place(state, &tool, at).is_some());
        if takes {
            state.mark_pointer_stale();
        }
        return takes;
    }
    let time_us = micros(state.clock.now());
    check_hold(state, &tool, time_us);
    let Some(near) = state.input.tablets.near(&tool) else {
        return false;
    };
    let Some(at) = near.at else {
        return false;
    };
    if near.lost {
        return true;
    }
    let (on, touches) = (near.surface().cloned(), !near.down.is_empty());
    if is_stranded(state, &tool) {
        return on.is_some();
    }
    let place = place(state, &tool, at);
    let changes = on.as_ref() != place.as_ref().map(|(surface, _)| surface);
    goes_on(
        state,
        &tool,
        place,
        changes.then_some(Lead::Looked),
        time_us,
    );
    framed(state, &tool, time_us);
    changes || (touches && on.is_some())
}

/// The client's surface that has `tool` at `at`: the one it touches, else the one there.
fn place(state: &State, tool: &ToolId, at: Point<f64, GlobalLogical>) -> Option<Place> {
    let known = state.input.tablets.tools.get(tool)?;
    let near = known.near.as_ref()?;
    if !near.down.is_empty() {
        let client = near.client.as_ref()?;
        let surface = client.surface.clone();
        let origin = state.touched_origin(&surface, at);
        return (surface.is_alive()).then(|| (surface, origin.unwrap_or(client.origin())));
    }
    if state.session_locked() {
        return None;
    }
    let hit = hit(state, near)?;
    let (surface, origin) = hit.pointer_focus()?;
    let takes_tools = known
        .handle
        .client_tools(&surface.client()?)
        .next()
        .is_some();
    if !takes_tools || !state.pointer_free_for(surface) {
        return None;
    }
    let turned = state.turned_motion_origin(Some(&hit), at);
    Some((surface.clone(), turned.unwrap_or(origin)))
}

impl State {
    /// Whether nothing but the client of `surface` has the pointer (its popups' grab, its
    /// constraint, a tool's touch).
    pub(super) fn pointer_free_for(&self, surface: &WlSurface) -> bool {
        let same = |other: &WlSurface| other.id().same_client_as(&surface.id());
        let grab = self.seat.pointer.with_grab(|_, grab| {
            grab.is::<ToolGrab>()
                || (grab.is::<PopupPointerGrab<State>>()
                    && self
                        .popup_grab_focus()
                        .is_some_and(|popup| same(&popup.top)))
        });
        grab.unwrap_or(true)
            && (!self.pointer_constrained()
                || self
                    .seat
                    .pointer
                    .current_focus()
                    .is_some_and(|on| same(&on)))
    }

    /// The origin of `surface`, which a tool or a finger at `at` touches, wherever that is:
    /// none while the surface is not shown, or `at` is off the plane of its turned window.
    pub(super) fn touched_origin(
        &self,
        surface: &WlSurface,
        at: Point<f64, GlobalLogical>,
    ) -> Option<Point<f64, GlobalLogical>> {
        let (root, origin) = self.surface_frame(surface)?;
        let Some(window) = self.window_of(&root) else {
            return Some(origin);
        };
        let hit = Hit::Surface {
            target: FocusTarget::Window(window),
            surface: surface.clone(),
            origin,
        };
        let turned = self.turned_motion_origin(Some(&hit), at);
        turned.or_else(|| self.window_projection(window).is_none().then_some(origin))
    }
}

/// Where `tablet` is on the desktop now, as its settings say: none without an output.
fn laid(state: &State, tablet: DeviceId) -> Option<Laid> {
    let tablet = state.input.tablets.plugged.get(&tablet)?;
    let (span, _) = tablet.span(state);
    let (fit, size_mm) = (tablet.settings.fit(), tablet.info.size_mm);
    span.lay(state, fit, size_mm, tablet.is_display())
}

/// What `kokectl input-devices` tells of tablet `id`: what it spans, and its settings.
pub(super) fn report(state: &State, id: DeviceId) -> Option<PlaceReport> {
    let tablet = state.input.tablets.plugged.get(&id)?;
    let (span, why) = tablet.span(state);
    Some(PlaceReport {
        output: span.connector().map(ToOwned::to_owned),
        why: why.word(),
        settings: tablet.settings.written(),
        waits: tablet.settings != state.config().input.tablet_settings(&tablet.info),
    })
}
