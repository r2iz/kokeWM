// SPDX-License-Identifier: GPL-3.0-or-later
//! The built-in floating policy (m2-plan 3.12, 3.13, appendix A): kokeWM's policy while no
//! other policy runs, and the answer in another policy's stead when it is late.
//!
//! It answers new requests only and never rearranges the windows there are, so that taking
//! over from another policy moves nothing on screen. The only state it keeps is the Alt+Tab
//! cycle while the user holds Alt, which a handover drops.
//!
//! - A new window goes on the output under the pointer (else the focused window's output,
//!   else the first output), at the first free step of a cascade from the top left of the
//!   part windows may use (a window the policy hid holds no step); a dialog goes over the
//!   middle of its parent. New windows take the focus.
//! - Alt+Tab and Alt+Shift+Tab visit the windows front to back (and back), minimized and
//!   hidden ones too: the window the cycle is on is shown, raised and focused, and hidden
//!   again when the cycle moves on. Releasing Alt keeps it; holding Tab goes on (the
//!   keyboard's repeat).
//! - Mod+Up maximizes the focused window and Mod+Down gives it its own size back; Alt+Mod+F
//!   makes it fullscreen, or takes it back from fullscreen. (Mod+drag moves and resizes
//!   windows in kokeWM itself, which tells the policy.)
//! - Ctrl+Mod and an arrow switch the output under the pointer to the group next to the one it
//!   shows on the grid of groups, that way (not past the grid's edge), when the policy
//!   declared groups (version 2; m4-plan 3.28). The Alt+Tab cycle switches a window's output
//!   to the window's group when that group hides it.
//! - When a monitor comes back, the windows kokeWM moved off it go back where they were.
//! - Only a client that held the keyboard may activate a window, or the user (picking it in an
//!   overview or a switcher). A token made with a click alone does not activate: FloatingPolicy
//!   keeps the SDK default's rule (`Activation.FromFocused`), not `FromFocusedOrClicked`, so a
//!   failover is never more permissive than the default.
//! - An output may switch to any group (version 2).

use crate::Policy;
use crate::contract::{
    ActivateGroupReply, ActivationSource, BindingAction, BindingDecl, BindingFlags, CallbackId,
    Command, DecorationMode, Event, GridCell, ManageHints, ManageReply, OutputInfo, Point,
    PolicyWindowId, Rect, Reply, Request, RequestKind, Size, TiledEdges, WindowAction, WindowInfo,
    WindowState, World,
};
use crate::{groups, tier};

/// The callback of Alt+Tab: the next window of the cycle.
pub const CYCLE_FORWARD: CallbackId = CallbackId(1);

/// The callback of Alt+Shift+Tab: the previous window of the cycle.
pub const CYCLE_BACKWARD: CallbackId = CallbackId(2);

/// The callback of Alt+Mod+F: the focused window fullscreen, or back from it.
pub const TOGGLE_FULLSCREEN: CallbackId = CallbackId(3);

/// The callbacks of Ctrl+Mod+Left, Right, Up and Down: the group next to the one the output
/// under the pointer shows, that way.
pub const GROUP_LEFT: CallbackId = CallbackId(4);
/// See [`GROUP_LEFT`].
pub const GROUP_RIGHT: CallbackId = CallbackId(5);
/// See [`GROUP_LEFT`].
pub const GROUP_UP: CallbackId = CallbackId(6);
/// See [`GROUP_LEFT`].
pub const GROUP_DOWN: CallbackId = CallbackId(7);

/// How far each new window of the cascade goes right and down, in logical pixels.
pub const CASCADE_STEP: f64 = 32.0;

/// The most steps a cascade takes before it starts over.
const CASCADE_STEPS: u32 = 1024;

/// kokeWM's built-in policy: see the module documentation.
#[derive(Debug, Default)]
pub struct FloatingPolicy {
    /// The Alt+Tab cycle while Alt is held.
    cycle: Option<Cycle>,
}

impl FloatingPolicy {
    /// The policy, with no cycle going.
    pub fn new() -> Self {
        Self::default()
    }

    /// The key bindings the policy declares.
    pub fn bindings() -> Vec<BindingDecl> {
        let decl = |spec: &str, action| BindingDecl {
            spec: spec.into(),
            action,
            flags: BindingFlags::default(),
        };
        // Holding Tab with Alt goes on through the windows.
        let cycle = |spec: &str, callback| BindingDecl {
            flags: BindingFlags {
                repeat: true,
                ..BindingFlags::default()
            },
            ..decl(spec, BindingAction::Callback(callback))
        };
        let close = || BindingAction::Focused(WindowAction::Close);
        let state = |state| BindingAction::Focused(WindowAction::SetState(state));
        vec![
            cycle("Alt+Tab", CYCLE_FORWARD),
            cycle("Alt+Shift+Tab", CYCLE_BACKWARD),
            decl("Mod+Q", close()),
            decl("Alt+F4", close()),
            decl("Mod+Up", state(WindowState::Maximized)),
            decl("Mod+Down", state(WindowState::Normal)),
            decl("Alt+Mod+F", BindingAction::Callback(TOGGLE_FULLSCREEN)),
            decl("Ctrl+Mod+Left", BindingAction::Callback(GROUP_LEFT)),
            decl("Ctrl+Mod+Right", BindingAction::Callback(GROUP_RIGHT)),
            decl("Ctrl+Mod+Up", BindingAction::Callback(GROUP_UP)),
            decl("Ctrl+Mod+Down", BindingAction::Callback(GROUP_DOWN)),
        ]
    }

    /// The output under `pointer` (else the focused window's, else the first) switches to
    /// the group next to the one it shows on the grid, by (`across`, `down`) cells.
    fn switch_group(world: &World, pointer: Option<Point>, across: i64, down: i64) -> Vec<Command> {
        let Some(output) = target_output(world, pointer) else {
            return Vec::new();
        };
        let cell = output
            .active_group
            .and_then(|shown| world.groups.iter().find(|g| g.id == shown))
            .and_then(|shown| shown.cell);
        let Some(cell) = cell else {
            return Vec::new();
        };
        let step = |at: u32, by: i64| u32::try_from(i64::from(at) + by).ok();
        let (Some(column), Some(row)) = (step(cell.column, across), step(cell.row, down)) else {
            return Vec::new();
        };
        let next = world
            .groups
            .iter()
            .find(|g| g.cell == Some(GridCell { column, row }) && groups::is_for(g, output));
        next.map(|group| Command::ActivateGroup {
            output: output.id,
            group: group.id,
            transition: None,
        })
        .into_iter()
        .collect()
    }

    /// The focused window fullscreen, or out of it (to the mode it had before) if it is.
    fn toggle_fullscreen(world: &World) -> Vec<Command> {
        let Some(focused) = world.window_focus.and_then(|id| window(world, id)) else {
            return Vec::new();
        };
        let state = if focused.state == WindowState::Fullscreen {
            WindowState::Normal
        } else {
            WindowState::Fullscreen
        };
        vec![Command::SetState {
            id: focused.id,
            state,
            transition: None,
        }]
    }

    /// One step of the Alt+Tab cycle, which starts from the focused window if none goes.
    fn cycle(&mut self, world: &World, forward: bool) -> Vec<Command> {
        let cycle = self.cycle.get_or_insert_with(|| Cycle::start(world));
        cycle.order.retain(|&id| window(world, id).is_some());
        if cycle.order.is_empty() {
            self.cycle = None;
            return Vec::new();
        }
        let mut commands = cycle.put_back(world);
        let next = cycle.next(forward);
        commands.extend(cycle.select(world, next));
        commands
    }
}

impl Policy for FloatingPolicy {
    fn decide(&mut self, world: &World, request: &Request) -> Reply {
        match &request.kind {
            RequestKind::Manage { hints, pointer, .. } => {
                Reply::Manage(place_new(world, hints, *pointer))
            }
            RequestKind::Binding { callback, pointer } => {
                let pointer = pointer.or(world.pointer);
                Reply::Commands(match *callback {
                    CYCLE_FORWARD => self.cycle(world, true),
                    CYCLE_BACKWARD => self.cycle(world, false),
                    TOGGLE_FULLSCREEN => Self::toggle_fullscreen(world),
                    GROUP_LEFT => Self::switch_group(world, pointer, -1, 0),
                    GROUP_RIGHT => Self::switch_group(world, pointer, 1, 0),
                    GROUP_UP => Self::switch_group(world, pointer, 0, -1),
                    GROUP_DOWN => Self::switch_group(world, pointer, 0, 1),
                    _ => Vec::new(),
                })
            }
            RequestKind::Activate { token, source, .. } => Reply::Allow(match source {
                Some(ActivationSource::Overview | ActivationSource::Switcher) => true,
                Some(ActivationSource::Client) | None => {
                    token.as_ref().is_some_and(|t| t.from_focused)
                }
            }),
            RequestKind::ActivateGroup { .. } => Reply::ActivateGroup(ActivateGroupReply {
                allow: true,
                transition: None,
            }),
            RequestKind::Toplevel(_) => Reply::Allow(true),
        }
    }

    fn notify(&mut self, world: &World, event: &Event) -> Vec<Command> {
        match event {
            Event::ModifiersReleased => {
                self.cycle = None;
                Vec::new()
            }
            Event::WindowUnmapped(id) => {
                if let Some(cycle) = &mut self.cycle {
                    cycle.forget(*id);
                }
                Vec::new()
            }
            Event::OutputsChanged(outputs) => return_home(world, outputs),
            _ => Vec::new(),
        }
    }

    fn handover(&mut self) {
        self.cycle = None;
    }
}

/// Where a new window goes and how it starts; the request's `pointer` is version 2's.
fn place_new(world: &World, hints: &ManageHints, pointer: Option<Point>) -> ManageReply {
    let parent = hints.parent.and_then(|id| window(world, id));
    let (x, y) = match parent {
        Some(parent) => over_parent(&parent.rect, hints.size),
        None => cascade(world, hints.size, pointer.or(world.pointer)),
    };
    ManageReply {
        x,
        y,
        size: None,
        state: hints.requested,
        focus: true,
        decoration: DecorationMode::Client,
        open: None,
        group: None,
        tiled: TiledEdges::NONE,
    }
}

/// A dialog's corner: over the middle of its parent, or a step into it before the dialog
/// has a size.
fn over_parent(parent: &Rect, size: Option<Size>) -> (f64, f64) {
    match size {
        Some(size) => (
            parent.x + (parent.width - size.width) / 2.0,
            parent.y + (parent.height - size.height) / 2.0,
        ),
        None => (parent.x + CASCADE_STEP, parent.y + CASCADE_STEP),
    }
}

/// The first free step of the cascade on the output a new window goes on whose window
/// fits on the usable part (by `size`, or half the part each way when the client chose
/// none); the first step if every one is taken. A window the policy or its group hid (on a
/// workspace of the C# default policy that is not shown) takes no step.
fn cascade(world: &World, size: Option<Size>, pointer: Option<Point>) -> (f64, f64) {
    let Some(area) = target_output(world, pointer).map(|o| o.usable) else {
        return (0.0, 0.0);
    };
    let size = size.unwrap_or(Size {
        width: area.width / 2.0,
        height: area.height / 2.0,
    });
    let corner = |step: u32| {
        let offset = CASCADE_STEP * f64::from(step);
        (area.x + offset, area.y + offset)
    };
    let fits = |&step: &u32| {
        let (x, y) = corner(step);
        step == 0
            || (x + size.width <= area.x + area.width && y + size.height <= area.y + area.height)
    };
    let taken = |(x, y): (f64, f64)| {
        world.windows.iter().any(|w| {
            !w.hidden_by_policy
                && !tier::hidden_by_group(world, w)
                && (w.rect.x - x).abs() < 0.5
                && (w.rect.y - y).abs() < 0.5
        })
    };
    (0..CASCADE_STEPS)
        .take_while(fits)
        .map(corner)
        .find(|&at| !taken(at))
        .unwrap_or_else(|| corner(0))
}

/// The monitor under the pointer, else the focused window's, else the first; a virtual output
/// is none.
fn target_output(world: &World, pointer: Option<Point>) -> Option<&OutputInfo> {
    let monitors = (world.outputs.iter()).filter(|o| !o.identity.is_virtual());
    let under_pointer = pointer.and_then(|Point { x, y }| {
        monitors.clone().find(|o| {
            let r = &o.rect;
            r.x <= x && x < r.x + r.width && r.y <= y && y < r.y + r.height
        })
    });
    let focused = || {
        let on = world
            .window_focus
            .and_then(|id| window(world, id))?
            .output?;
        monitors.clone().find(|o| o.id == on)
    };
    under_pointer
        .or_else(focused)
        .or_else(|| monitors.clone().next())
}

/// Puts the windows kokeWM moved off a monitor that is among `outputs` again back where
/// they were.
fn return_home(world: &World, outputs: &[OutputInfo]) -> Vec<Command> {
    world
        .windows
        .iter()
        .filter_map(|w| {
            let home = w.home.as_ref()?;
            outputs
                .iter()
                .any(|o| o.identity.is_same_monitor(&home.head))
                .then_some(Command::Place {
                    id: w.id,
                    rect: home.rect,
                    transition: None,
                })
        })
        .collect()
}

fn window(world: &World, id: PolicyWindowId) -> Option<&WindowInfo> {
    world.windows.iter().find(|w| w.id == id)
}

/// The Alt+Tab cycle while Alt is held.
#[derive(Debug)]
struct Cycle {
    /// The windows it visits: front to back as they were when it started.
    order: Vec<PolicyWindowId>,
    /// The window it is on (at first, the focused window).
    selected: Option<PolicyWindowId>,
    /// What it did to show the selected window, which it undoes when it moves on.
    shown: Shown,
}

#[derive(Copy, Clone, Debug, Default)]
struct Shown {
    unminimized: bool,
    unhidden: bool,
}

impl Cycle {
    fn start(world: &World) -> Self {
        Self {
            order: world.stack.clone(),
            selected: world.window_focus,
            shown: Shown::default(),
        }
    }

    /// Hides the selected window again if the cycle showed it.
    fn put_back(&mut self, world: &World) -> Vec<Command> {
        let shown = std::mem::take(&mut self.shown);
        let Some(id) = self.selected.filter(|&id| window(world, id).is_some()) else {
            return Vec::new();
        };
        let mut commands = Vec::new();
        if shown.unminimized {
            commands.push(Command::SetMinimized {
                id,
                minimized: true,
                transition: None,
            });
        }
        if shown.unhidden {
            commands.push(Command::SetVisible { id, visible: false });
        }
        commands
    }

    /// The window after (or before) the selected one; `order` is not empty.
    fn next(&self, forward: bool) -> PolicyWindowId {
        let len = self.order.len();
        let at = self
            .selected
            .and_then(|id| self.order.iter().position(|&w| w == id));
        let index = match (at, forward) {
            (Some(at), true) => (at + 1) % len,
            (Some(at), false) => (at + len - 1) % len,
            (None, true) => 0,
            (None, false) => len - 1,
        };
        self.order[index]
    }

    /// Shows, raises and focuses window `id`, which the cycle is on from now (its output
    /// switches to its group if that group hides it).
    fn select(&mut self, world: &World, id: PolicyWindowId) -> Vec<Command> {
        let mut commands = Vec::new();
        if let Some(info) = window(world, id) {
            if let (true, Some(output), Some(group)) =
                (tier::hidden_by_group(world, info), info.output, info.group)
            {
                commands.push(Command::ActivateGroup {
                    output,
                    group,
                    transition: None,
                });
            }
            if info.minimized {
                commands.push(Command::SetMinimized {
                    id,
                    minimized: false,
                    transition: None,
                });
            }
            if info.hidden_by_policy {
                commands.push(Command::SetVisible { id, visible: true });
            }
            self.shown = Shown {
                unminimized: info.minimized,
                unhidden: info.hidden_by_policy,
            };
        }
        commands.extend([Command::Raise { id }, Command::Focus { id }]);
        self.selected = Some(id);
        commands
    }

    /// Window `id` went.
    fn forget(&mut self, id: PolicyWindowId) {
        self.order.retain(|&w| w != id);
        if self.selected == Some(id) {
            self.selected = None;
            self.shown = Shown::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CYCLE_BACKWARD, CYCLE_FORWARD, FloatingPolicy, GROUP_DOWN, GROUP_LEFT, GROUP_RIGHT,
        GROUP_UP, TOGGLE_FULLSCREEN,
    };
    use crate::Policy;
    use crate::contract::{
        ActivateGroupReply, ActivationSource, ActivationToken, BindingAction, BindingFlags,
        CallbackId, Command, DecorationMode, Event, FullscreenAction, GridCell, GroupDecl, GroupId,
        GroupSwitchCause, HeadIdentity, Home, ManageHints, ManageReply, OutputInfo, OwnerKind,
        Point, PolicyOutputId, PolicyWindowId, Rect, Reply, Request, RequestKind, Size, TiledEdges,
        ToplevelAction, ToplevelRequest, WindowAction, WindowInfo, WindowState, World,
    };

    fn id(index: u32) -> PolicyWindowId {
        PolicyWindowId {
            index,
            generation: 0,
        }
    }

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn head(connector: &str) -> HeadIdentity {
        HeadIdentity {
            make: "Maker".into(),
            model: "27M2V".into(),
            serial: String::new(),
            connector: connector.into(),
        }
    }

    /// An output whose usable part leaves out a 30 px panel at its top.
    fn output(n: u32, at: Rect) -> OutputInfo {
        OutputInfo {
            id: PolicyOutputId(n),
            identity: head(&format!("DP-{n}")),
            rect: at,
            usable: rect(at.x, at.y + 30.0, at.width, at.height - 30.0),
            scale: 1.0,
            powered: true,
            active_group: None,
        }
    }

    fn window(n: u32, at: Rect) -> WindowInfo {
        WindowInfo {
            id: id(n),
            app_id: String::new(),
            title: String::new(),
            rect: at,
            output: Some(PolicyOutputId(0)),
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

    /// Two outputs side by side, the pointer on the first, no windows.
    fn desk() -> World {
        World {
            serial: 1,
            outputs: vec![
                output(0, rect(0.0, 0.0, 1920.0, 1080.0)),
                output(1, rect(1920.0, 0.0, 1280.0, 1024.0)),
            ],
            windows: Vec::new(),
            stack: Vec::new(),
            window_focus: None,
            keyboard_owner_kind: OwnerKind::None,
            pointer: Some(Point { x: 10.0, y: 10.0 }),
            groups: Vec::new(),
        }
    }

    /// `desk` with windows `ns` (front to back) cascaded on the first output, the front one
    /// focused.
    fn desk_with(ns: &[u32]) -> World {
        let mut world = desk();
        for (k, &n) in ns.iter().enumerate() {
            let at = 100.0 * k as f64;
            world.windows.push(window(n, rect(at, at, 400.0, 300.0)));
            world.stack.push(id(n));
        }
        world.window_focus = ns.first().map(|&n| id(n));
        world
    }

    fn hints() -> ManageHints {
        ManageHints {
            app_id: "foot".into(),
            title: String::new(),
            parent: None,
            size: None,
            min_size: None,
            max_size: None,
            requested: WindowState::Normal,
            modal: false,
            toplevel_tag: String::new(),
            toplevel_description: String::new(),
        }
    }

    fn manage(policy: &mut FloatingPolicy, world: &World, hints: ManageHints) -> ManageReply {
        let request = Request {
            seq: 1,
            budget_ms: 100,
            kind: RequestKind::Manage {
                id: id(99),
                hints,
                pointer: None,
            },
        };
        match policy.decide(world, &request) {
            Reply::Manage(reply) => reply,
            other => panic!("a manage request is answered with a placement: {other:?}"),
        }
    }

    fn at(reply: &ManageReply) -> (f64, f64) {
        (reply.x, reply.y)
    }

    /// Adds window `n`, placed where `policy` says, to `world`, in front.
    fn map_new(policy: &mut FloatingPolicy, world: &mut World, n: u32, size: (f64, f64)) {
        let reply = manage(policy, world, hints());
        world
            .windows
            .push(window(n, rect(reply.x, reply.y, size.0, size.1)));
        world.stack.insert(0, id(n));
    }

    #[test]
    fn new_windows_cascade_from_the_top_left_of_the_usable_part() {
        let mut policy = FloatingPolicy::new();
        let mut world = desk();

        let first = manage(&mut policy, &world, hints());
        assert_eq!(
            first,
            ManageReply {
                x: 0.0,
                y: 30.0,
                size: None,
                state: WindowState::Normal,
                focus: true,
                decoration: DecorationMode::Client,
                open: None,
                group: None,
                tiled: TiledEdges::NONE
            },
            "below the panel; the client chooses the size; it takes the focus"
        );
        map_new(&mut policy, &mut world, 1, (400.0, 300.0));
        map_new(&mut policy, &mut world, 2, (400.0, 300.0));
        map_new(&mut policy, &mut world, 3, (400.0, 300.0));
        let corners: Vec<(f64, f64)> = world.windows.iter().map(|w| (w.rect.x, w.rect.y)).collect();
        assert_eq!(corners, [(0.0, 30.0), (32.0, 62.0), (64.0, 94.0)]);

        world.windows.remove(1);
        world.stack.retain(|&w| w != id(2));
        assert_eq!(
            at(&manage(&mut policy, &world, hints())),
            (32.0, 62.0),
            "the first free step"
        );
    }

    /// The cascade starts over when the next step would not fit: by the client's size when
    /// it chose one, else as if the window took half of each way.
    #[test]
    fn the_cascade_starts_over_where_the_window_would_not_fit() {
        let mut policy = FloatingPolicy::new();
        let mut world = desk();
        for n in 0..17 {
            map_new(&mut policy, &mut world, n, (100.0, 100.0));
        }
        // Half of 1050 is 525: step 16 ends at 30 + 512 + 525 = 1067, step 17 past 1080.
        assert_eq!(
            at(&manage(&mut policy, &world, hints())),
            (0.0, 30.0),
            "after 17 steps"
        );
        let small = ManageHints {
            size: Some(Size {
                width: 100.0,
                height: 100.0,
            }),
            ..hints()
        };
        world.windows.retain(|w| w.id != id(0));
        assert_eq!(at(&manage(&mut policy, &world, small.clone())), (0.0, 30.0));
        world.windows.push(window(0, rect(0.0, 30.0, 100.0, 100.0)));
        assert_eq!(
            at(&manage(&mut policy, &world, small)),
            (544.0, 574.0),
            "a small window fits further down"
        );
    }

    /// A window the policy hid (on a workspace of the C# default policy not shown, say) takes
    /// no step of the cascade; a minimized one does.
    #[test]
    fn a_window_the_policy_hid_takes_no_step_of_the_cascade() {
        let mut policy = FloatingPolicy::new();
        let mut world = desk();
        world.windows.push(WindowInfo {
            hidden_by_policy: true,
            ..window(1, rect(0.0, 30.0, 400.0, 300.0))
        });
        world.windows.push(WindowInfo {
            minimized: true,
            ..window(2, rect(32.0, 62.0, 400.0, 300.0))
        });
        assert_eq!(at(&manage(&mut policy, &world, hints())), (0.0, 30.0));
        world.windows.push(window(3, rect(0.0, 30.0, 400.0, 300.0)));
        assert_eq!(at(&manage(&mut policy, &world, hints())), (64.0, 94.0));
    }

    #[test]
    fn a_new_window_goes_on_the_output_under_the_pointer() {
        let mut policy = FloatingPolicy::new();
        let mut world = desk();
        world.pointer = Some(Point {
            x: 2500.0,
            y: 500.0,
        });
        assert_eq!(at(&manage(&mut policy, &world, hints())), (1920.0, 30.0));

        // Off every output: the focused window's.
        world.pointer = Some(Point { x: -5.0, y: -5.0 });
        let mut focused = window(1, rect(2000.0, 100.0, 400.0, 300.0));
        focused.output = Some(PolicyOutputId(1));
        world.windows.push(focused);
        world.stack.push(id(1));
        world.window_focus = Some(id(1));
        assert_eq!(at(&manage(&mut policy, &world, hints())), (1920.0, 30.0));

        // No focus either: the first output.
        world.window_focus = None;
        assert_eq!(at(&manage(&mut policy, &world, hints())), (0.0, 30.0));

        // No output: the origin.
        world.outputs.clear();
        assert_eq!(at(&manage(&mut policy, &world, hints())), (0.0, 0.0));
    }

    /// Neither the pointer nor the focus on a virtual output takes a new window there.
    #[test]
    fn a_new_window_goes_on_no_virtual_output_unasked() {
        let mut world = desk_with(&[1]);
        world.outputs[0].identity = HeadIdentity {
            make: "kokeWM".to_owned(),
            model: "Virtual".to_owned(),
            serial: String::new(),
            connector: "VIRTUAL-1".to_owned(),
        };
        world.windows[0].output = Some(world.outputs[0].id);
        let monitor = world.outputs[1].usable;
        for pointer in [world.pointer, None] {
            world.pointer = pointer;
            let reply = manage(&mut FloatingPolicy::default(), &world, hints());
            let (x, y) = at(&reply);
            assert!(monitor.x <= x && x < monitor.x + monitor.width, "{x}");
            assert!(monitor.y <= y && y < monitor.y + monitor.height, "{y}");
        }
    }

    /// Version 2 sends no pointer with the world: the request carries it.
    #[test]
    fn a_new_window_goes_on_the_output_under_the_request_s_pointer() {
        let mut policy = FloatingPolicy::new();
        let mut world = desk();
        world.pointer = None;
        let request = Request {
            seq: 1,
            budget_ms: 100,
            kind: RequestKind::Manage {
                id: id(99),
                hints: hints(),
                pointer: Some(Point {
                    x: 2500.0,
                    y: 500.0,
                }),
            },
        };
        let Reply::Manage(placed) = policy.decide(&world, &request) else {
            panic!("a manage request is answered with a placement");
        };
        assert_eq!(at(&placed), (1920.0, 30.0));
    }

    /// The user's own pick (an overview, a switcher) activates; a client needs the keyboard.
    #[test]
    fn the_user_s_pick_activates_a_window() {
        let mut policy = FloatingPolicy::new();
        let world = desk_with(&[1, 2]);
        let activate = |token: Option<bool>, source| Request {
            seq: 2,
            budget_ms: 100,
            kind: RequestKind::Activate {
                id: id(2),
                token: token.map(|from_focused| ActivationToken {
                    from_focused,
                    from_press: false,
                }),
                source,
                mode: None,
            },
        };
        let cases = [
            (None, Some(ActivationSource::Overview), true),
            (None, Some(ActivationSource::Switcher), true),
            (Some(true), Some(ActivationSource::Client), true),
            (Some(false), Some(ActivationSource::Client), false),
            (None, Some(ActivationSource::Client), false),
        ];
        for (token, source, allowed) in cases {
            assert_eq!(
                policy.decide(&world, &activate(token, source)),
                Reply::Allow(allowed),
                "{token:?} {source:?}"
            );
        }
    }

    /// Two outputs: DP-0 with groups 1, 2 and 3 on cells (0, 0), (1, 0), (0, 1), showing 1;
    /// DP-1 with group 4 at (1, 0), showing it.
    fn grouped_desk() -> World {
        let mut world = desk();
        let group = |n: u32, on: &str, column, row| GroupDecl {
            id: GroupId(n),
            name: String::new(),
            output: Some(head(on)),
            cell: Some(GridCell { column, row }),
        };
        world.groups = vec![
            group(1, "DP-0", 0, 0),
            group(2, "DP-0", 1, 0),
            group(3, "DP-0", 0, 1),
            group(4, "DP-1", 1, 0),
        ];
        world.outputs[0].active_group = Some(GroupId(1));
        world.outputs[1].active_group = Some(GroupId(4));
        world
    }

    fn switch(policy: &mut FloatingPolicy, world: &World, callback: CallbackId, x: f64) -> Reply {
        policy.decide(
            world,
            &Request {
                seq: 5,
                budget_ms: 50,
                kind: RequestKind::Binding {
                    callback,
                    pointer: Some(Point { x, y: 10.0 }),
                },
            },
        )
    }

    /// m4-plan 3.28: Ctrl+Mod and an arrow switch the output under the pointer to the next
    /// group on its grid, not past the grid's edge, nor to another monitor's group.
    #[test]
    fn ctrl_mod_and_an_arrow_switch_the_outputs_group() {
        let mut policy = FloatingPolicy::new();
        let world = grouped_desk();
        let to = |output: u32, group: u32| {
            Reply::Commands(vec![Command::ActivateGroup {
                output: PolicyOutputId(output),
                group: GroupId(group),
                transition: None,
            }])
        };
        let none = Reply::Commands(Vec::new());
        assert_eq!(switch(&mut policy, &world, GROUP_RIGHT, 10.0), to(0, 2));
        assert_eq!(switch(&mut policy, &world, GROUP_DOWN, 10.0), to(0, 3));
        assert_eq!(
            switch(&mut policy, &world, GROUP_LEFT, 10.0),
            none,
            "the edge"
        );
        assert_eq!(
            switch(&mut policy, &world, GROUP_UP, 10.0),
            none,
            "the edge"
        );
        assert_eq!(
            switch(&mut policy, &world, GROUP_LEFT, 2000.0),
            none,
            "DP-1 has no group at (0, 0)"
        );
        assert_eq!(
            switch(&mut policy, &desk(), GROUP_RIGHT, 10.0),
            none,
            "no groups"
        );
        let specs: Vec<String> = FloatingPolicy::bindings()
            .into_iter()
            .map(|b| b.spec)
            .collect();
        for spec in [
            "Ctrl+Mod+Left",
            "Ctrl+Mod+Right",
            "Ctrl+Mod+Up",
            "Ctrl+Mod+Down",
        ] {
            assert!(specs.iter().any(|s| s == spec), "{spec}");
        }
    }

    /// m4-plan 3.28: the Alt+Tab cycle reaches a window its group hides by switching its
    /// output to that group first.
    #[test]
    fn the_cycle_switches_to_the_group_of_a_window_it_hides() {
        let mut policy = FloatingPolicy::new();
        let mut world = grouped_desk();
        let mut front = window(1, rect(0.0, 0.0, 400.0, 300.0));
        front.group = Some(GroupId(1));
        let mut other = window(2, rect(100.0, 100.0, 400.0, 300.0));
        other.group = Some(GroupId(2));
        world.windows = vec![front, other];
        world.stack = vec![id(1), id(2)];
        world.window_focus = Some(id(1));

        let Reply::Commands(commands) = switch(&mut policy, &world, CYCLE_FORWARD, 10.0) else {
            panic!("commands");
        };
        assert_eq!(
            commands,
            [
                Command::ActivateGroup {
                    output: PolicyOutputId(0),
                    group: GroupId(2),
                    transition: None
                },
                Command::Raise { id: id(2) },
                Command::Focus { id: id(2) },
            ]
        );
    }

    /// m4-stage2-freeze 7.2: FloatingPolicy lets every switch of a group happen.
    #[test]
    fn an_output_may_switch_its_group() {
        let mut policy = FloatingPolicy::new();
        let request = Request {
            seq: 4,
            budget_ms: 100,
            kind: RequestKind::ActivateGroup {
                output: PolicyOutputId(0),
                group: GroupId(3),
                cause: GroupSwitchCause::Expo,
                mode: None,
            },
        };
        assert_eq!(
            policy.decide(&desk(), &request),
            Reply::ActivateGroup(ActivateGroupReply {
                allow: true,
                transition: None,
            })
        );
    }

    /// m6-stage3-freeze 3 (rows 0d, 3, 7, 8): FloatingPolicy lets a taskbar do what it asks.
    #[test]
    fn a_taskbar_may_do_what_it_asks() {
        let mut policy = FloatingPolicy::new();
        let actions = [
            ToplevelAction::Activate,
            ToplevelAction::Close,
            ToplevelAction::SetMinimized(true),
            ToplevelAction::SetMaximized(false),
            ToplevelAction::SetFullscreen(FullscreenAction {
                fullscreen: true,
                output: Some(PolicyOutputId(0)),
            }),
        ];
        for action in actions {
            let request = Request {
                seq: 5,
                budget_ms: 100,
                kind: RequestKind::Toplevel(ToplevelRequest { id: id(1), action }),
            };
            assert_eq!(
                policy.decide(&desk(), &request),
                Reply::Allow(true),
                "{action:?}"
            );
        }
    }

    #[test]
    fn a_dialog_goes_over_the_middle_of_its_parent() {
        let mut policy = FloatingPolicy::new();
        let mut world = desk();
        world
            .windows
            .push(window(1, rect(300.0, 200.0, 800.0, 600.0)));
        world.stack.push(id(1));
        let dialog = |size| ManageHints {
            parent: Some(id(1)),
            size,
            ..hints()
        };

        let sized = Some(Size {
            width: 200.0,
            height: 100.0,
        });
        assert_eq!(
            at(&manage(&mut policy, &world, dialog(sized))),
            (600.0, 450.0)
        );
        assert_eq!(
            at(&manage(&mut policy, &world, dialog(None))),
            (332.0, 232.0),
            "of a size not chosen yet: a step into the parent"
        );
    }

    #[test]
    fn a_window_starts_in_the_state_its_client_asked_for() {
        let mut policy = FloatingPolicy::new();
        let fullscreen = ManageHints {
            requested: WindowState::Fullscreen,
            ..hints()
        };
        assert_eq!(
            manage(&mut policy, &desk(), fullscreen).state,
            WindowState::Fullscreen
        );
    }

    #[test]
    fn only_a_client_with_the_keyboard_activates_a_window() {
        let mut policy = FloatingPolicy::new();
        let activate = |from_focused| Request {
            seq: 2,
            budget_ms: 100,
            kind: RequestKind::Activate {
                id: id(1),
                token: Some(ActivationToken {
                    from_focused,
                    from_press: false,
                }),
                source: None,
                mode: None,
            },
        };
        let world = desk_with(&[1, 2]);
        assert_eq!(policy.decide(&world, &activate(true)), Reply::Allow(true));
        assert_eq!(policy.decide(&world, &activate(false)), Reply::Allow(false));
    }

    /// m8-stage5-freeze 1.1 (the fifth amendment, judgment-log 148): a client's token made with
    /// a click but not by the client that held the keyboard does not activate (the SDK
    /// default's rule); one made with a click by that client does.
    #[test]
    fn a_token_made_with_a_click_alone_does_not_activate() {
        let mut policy = FloatingPolicy::new();
        let activate = |from_focused| Request {
            seq: 2,
            budget_ms: 100,
            kind: RequestKind::Activate {
                id: id(1),
                token: Some(ActivationToken {
                    from_focused,
                    from_press: true,
                }),
                source: Some(ActivationSource::Client),
                mode: None,
            },
        };
        let world = desk_with(&[1, 2]);
        assert_eq!(policy.decide(&world, &activate(false)), Reply::Allow(false));
        assert_eq!(policy.decide(&world, &activate(true)), Reply::Allow(true));
    }

    #[test]
    fn the_policy_binds_alt_tab_and_close() {
        let bindings = FloatingPolicy::bindings();
        let action = |spec: &str| {
            bindings
                .iter()
                .find(|b| b.spec == spec)
                .map(|b| b.action.clone())
        };
        assert_eq!(
            action("Alt+Tab"),
            Some(BindingAction::Callback(CYCLE_FORWARD))
        );
        assert_eq!(
            action("Alt+Shift+Tab"),
            Some(BindingAction::Callback(CYCLE_BACKWARD))
        );
        for close in ["Mod+Q", "Alt+F4"] {
            assert_eq!(
                action(close),
                Some(BindingAction::Focused(WindowAction::Close))
            );
        }
    }

    /// Holding Tab with Alt goes on through the windows (the keyboard's repeat); nothing else
    /// repeats, and none applies while the screen is locked or a client inhibits shortcuts.
    #[test]
    fn the_cycle_repeats_and_nothing_applies_when_locked_or_inhibited() {
        for decl in FloatingPolicy::bindings() {
            let cycles = decl.spec.starts_with("Alt+") && decl.spec.ends_with("Tab");
            assert_eq!(
                decl.flags,
                BindingFlags {
                    repeat: cycles,
                    when_locked: false,
                    when_inhibited: false,
                },
                "{}",
                decl.spec
            );
        }
    }

    #[test]
    fn the_policy_binds_maximize_restore_and_fullscreen() {
        let bindings = FloatingPolicy::bindings();
        let action = |spec: &str| {
            bindings
                .iter()
                .find(|b| b.spec == spec)
                .map(|b| b.action.clone())
        };
        assert_eq!(
            action("Mod+Up"),
            Some(BindingAction::Focused(WindowAction::SetState(
                WindowState::Maximized
            )))
        );
        assert_eq!(
            action("Mod+Down"),
            Some(BindingAction::Focused(WindowAction::SetState(
                WindowState::Normal
            )))
        );
        assert_eq!(
            action("Alt+Mod+F"),
            Some(BindingAction::Callback(TOGGLE_FULLSCREEN))
        );
    }

    #[test]
    fn alt_mod_f_makes_the_focused_window_fullscreen_and_back() {
        let mut policy = FloatingPolicy::new();
        let mut world = desk_with(&[1, 2]);

        assert_eq!(
            press(&mut policy, &mut world, TOGGLE_FULLSCREEN),
            [Command::SetState {
                id: id(1),
                state: WindowState::Fullscreen,
                transition: None
            }]
        );
        assert_eq!(
            press(&mut policy, &mut world, TOGGLE_FULLSCREEN),
            [Command::SetState {
                id: id(1),
                state: WindowState::Normal,
                transition: None
            }]
        );

        world.window_focus = None;
        assert_eq!(
            press(&mut policy, &mut world, TOGGLE_FULLSCREEN),
            [],
            "no window has the focus"
        );
    }

    /// Applies `commands` to `world` as kokeWM would.
    fn apply(world: &mut World, commands: &[Command]) {
        for command in commands {
            match *command {
                Command::Raise { id } => {
                    world.stack.retain(|&w| w != id);
                    world.stack.insert(0, id);
                }
                Command::Focus { id } => world.window_focus = Some(id),
                Command::SetMinimized { id, minimized, .. } => {
                    window_mut(world, id).minimized = minimized;
                }
                Command::SetVisible { id, visible } => {
                    window_mut(world, id).hidden_by_policy = !visible;
                }
                Command::Place { id, rect, .. } => {
                    let outputs = world.outputs.clone();
                    let w = window_mut(world, id);
                    let from = w.rect;
                    w.home = w
                        .home
                        .take()
                        .filter(|home| home.kept_by_place(w.output, &from, &rect, &outputs));
                    w.rect = rect;
                }
                Command::SetState { id, state, .. } => window_mut(world, id).state = state,
                ref other => panic!("not a command of the bindings: {other:?}"),
            }
        }
    }

    fn window_mut(world: &mut World, n: PolicyWindowId) -> &mut WindowInfo {
        world
            .windows
            .iter_mut()
            .find(|w| w.id == n)
            .expect("a window of the world")
    }

    /// One press of the binding with `callback`: its commands, applied to `world`.
    fn press(policy: &mut FloatingPolicy, world: &mut World, callback: CallbackId) -> Vec<Command> {
        let request = Request {
            seq: 3,
            budget_ms: 50,
            kind: RequestKind::Binding {
                callback,
                pointer: None,
            },
        };
        let Reply::Commands(commands) = policy.decide(world, &request) else {
            panic!("a binding is answered with commands");
        };
        apply(world, &commands);
        commands
    }

    fn release_alt(policy: &mut FloatingPolicy, world: &World) {
        assert_eq!(policy.notify(world, &Event::ModifiersReleased), []);
    }

    #[test]
    fn alt_tab_visits_the_windows_front_to_back_and_alt_keeps_the_last() {
        let mut policy = FloatingPolicy::new();
        let mut world = desk_with(&[1, 2, 3]);

        assert_eq!(
            press(&mut policy, &mut world, CYCLE_FORWARD),
            [Command::Raise { id: id(2) }, Command::Focus { id: id(2) }]
        );
        press(&mut policy, &mut world, CYCLE_FORWARD);
        assert_eq!(world.window_focus, Some(id(3)), "the cycle keeps its order");
        press(&mut policy, &mut world, CYCLE_FORWARD);
        assert_eq!(world.window_focus, Some(id(1)), "and goes round");
        press(&mut policy, &mut world, CYCLE_BACKWARD);
        assert_eq!(world.window_focus, Some(id(3)));
        release_alt(&mut policy, &world);

        assert_eq!(world.stack, [id(3), id(1), id(2)]);
        press(&mut policy, &mut world, CYCLE_FORWARD);
        assert_eq!(
            world.window_focus,
            Some(id(1)),
            "a new cycle starts from the focused window, in the new order"
        );
    }

    #[test]
    fn alt_tab_shows_minimized_and_hidden_windows_while_on_them() {
        let mut policy = FloatingPolicy::new();
        let mut world = desk_with(&[1, 2, 3]);
        window_mut(&mut world, id(2)).minimized = true;
        window_mut(&mut world, id(3)).hidden_by_policy = true;

        assert_eq!(
            press(&mut policy, &mut world, CYCLE_FORWARD),
            [
                Command::SetMinimized {
                    id: id(2),
                    minimized: false,
                    transition: None
                },
                Command::Raise { id: id(2) },
                Command::Focus { id: id(2) },
            ]
        );
        assert_eq!(
            press(&mut policy, &mut world, CYCLE_FORWARD),
            [
                Command::SetMinimized {
                    id: id(2),
                    minimized: true,
                    transition: None
                },
                Command::SetVisible {
                    id: id(3),
                    visible: true
                },
                Command::Raise { id: id(3) },
                Command::Focus { id: id(3) },
            ],
            "the window passed over is minimized again"
        );
        release_alt(&mut policy, &world);

        let shown = |w: &World, n| {
            !w.windows
                .iter()
                .any(|i| i.id == id(n) && (i.minimized || i.hidden_by_policy))
        };
        assert!(
            shown(&world, 3),
            "the window Alt was released on stays shown"
        );
        assert!(!shown(&world, 2));
        assert_eq!(world.window_focus, Some(id(3)));
    }

    #[test]
    fn a_window_that_goes_leaves_the_cycle() {
        let mut policy = FloatingPolicy::new();
        let mut world = desk_with(&[1, 2, 3]);
        press(&mut policy, &mut world, CYCLE_FORWARD);

        world.windows.retain(|w| w.id != id(3));
        world.stack.retain(|&w| w != id(3));
        assert_eq!(policy.notify(&world, &Event::WindowUnmapped(id(3))), []);
        press(&mut policy, &mut world, CYCLE_FORWARD);
        assert_eq!(world.window_focus, Some(id(1)), "past the window that went");
    }

    /// A handover drops the cycle: the next press starts a new one from the focused window
    /// and does not hide what the old cycle showed.
    #[test]
    fn a_handover_drops_the_cycle() {
        let mut policy = FloatingPolicy::new();
        let mut world = desk_with(&[1, 2, 3]);
        window_mut(&mut world, id(2)).minimized = true;
        press(&mut policy, &mut world, CYCLE_FORWARD);
        assert_eq!(world.window_focus, Some(id(2)));

        policy.handover();

        assert_eq!(
            press(&mut policy, &mut world, CYCLE_FORWARD),
            [Command::Raise { id: id(1) }, Command::Focus { id: id(1) }]
        );
    }

    #[test]
    fn alt_tab_without_windows_does_nothing() {
        let mut policy = FloatingPolicy::new();
        let mut world = desk();
        assert_eq!(press(&mut policy, &mut world, CYCLE_FORWARD), []);
        assert_eq!(
            press(&mut policy, &mut world, CallbackId(77)),
            [],
            "an unknown callback"
        );
    }

    #[test]
    fn windows_go_back_when_their_monitor_comes_back() {
        let mut policy = FloatingPolicy::new();
        let mut world = desk_with(&[1, 2]);
        let back = rect(2100.0, 100.0, 400.0, 300.0);
        window_mut(&mut world, id(1)).home = Some(Home {
            head: head("DP-1"),
            rect: back,
        });
        window_mut(&mut world, id(2)).home = Some(Home {
            head: head("DP-7"),
            rect: back,
        });

        let outputs = world.outputs.clone();
        assert_eq!(
            policy.notify(&world, &Event::OutputsChanged(outputs)),
            [Command::Place {
                id: id(1),
                rect: back,
                transition: None
            }],
            "DP-1 is there, DP-7 is not"
        );
    }

    /// A monitor with a serial is the same monitor on any connector; one without is told
    /// apart by its connector.
    #[test]
    fn a_monitor_with_a_serial_comes_back_on_any_connector() {
        let mut policy = FloatingPolicy::new();
        let mut world = desk_with(&[1]);
        let back = rect(2100.0, 100.0, 400.0, 300.0);
        let mut serial = head("DP-9");
        serial.serial = "S1".into();
        window_mut(&mut world, id(1)).home = Some(Home {
            head: serial,
            rect: back,
        });
        world.outputs[1].identity.serial = "S1".into();

        let outputs = world.outputs.clone();
        assert_eq!(
            policy.notify(&world, &Event::OutputsChanged(outputs)),
            [Command::Place {
                id: id(1),
                rect: back,
                transition: None
            }]
        );
    }

    /// m7 dog2 (the user's Q2): a window moved onto another output while its monitor was
    /// away (kokeWM's world drops its home: `Home::kept_by_place`) stays when the monitor
    /// comes back; one moved on the output it went to goes back.
    #[test]
    fn a_window_moved_onto_another_output_stays_when_its_monitor_comes_back() {
        let mut policy = FloatingPolicy::new();
        let mut world = desk_with(&[1, 2]);
        let back = rect(3300.0, 100.0, 400.0, 300.0);
        for n in [1, 2] {
            window_mut(&mut world, id(n)).home = Some(Home {
                head: head("DP-7"),
                rect: back,
            });
        }
        let place = |n: u32, at: Rect| Command::Place {
            id: id(n),
            rect: at,
            transition: None,
        };
        apply(
            &mut world,
            &[
                place(1, rect(2000.0, 100.0, 400.0, 300.0)),
                place(2, rect(500.0, 500.0, 400.0, 300.0)),
            ],
        );
        world
            .outputs
            .push(output(7, rect(3200.0, 0.0, 1920.0, 1080.0)));

        let outputs = world.outputs.clone();
        assert_eq!(
            policy.notify(&world, &Event::OutputsChanged(outputs)),
            [place(2, back)],
            "the window moved onto DP-1 stays"
        );
    }
}
