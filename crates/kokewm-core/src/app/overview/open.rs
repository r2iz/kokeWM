// SPDX-License-Identifier: GPL-3.0-or-later
//! An open declared overview mode (O3; m7-plan 4.6, 4.9, 4.11; m7-stage4-freeze 1.4): its
//! life on the generic state machine (`machine`, `Mode::Declared`), its live scene and
//! driven values while it is open (J-6689), its input, and the Custom round trip.
//!
//! | Part | |
//! |---|---|
//! | here | open (a binding of the chain, the pointer's entry), the opening and closing motions, a choice asked of the policy (`Activate.mode`, `ActivateGroupRequest.mode`), close, the ends at once, frames |
//! | [`keys`] | the declared keys, the release of the held modifiers |
//! | [`pointer`] | hover, clicks, the drag and its snap, the wheel, a drop's press and lift |
//! | [`send`] | a send of a window into a group of the output's grid (version 5; m8-plan 3.3) |
//! | [`flight`] | where a carried window's thumbnail is drawn: lifted, and flying to its tile (pure) |
//! | [`carry`] | what the open mode draws of the windows it carries, each frame, and their flights' starts and landings |
//! | [`chain`] | the entry binding chain (J-5398): config.toml's actions, the pointer's entry, the switcher's default keys |
//! | [`custom`] | the Custom requests: rising numbers, applied once, lapsing |
//! | [`seam`] | the seam with DRAW (`app::overview_draw`): the drawn frame's hits of this open |
//!
//! | Closing | A choice | A refusal |
//! |---|---|---|
//! | `AtOnce` | asked, and the mode is gone at once | nothing more |
//! | `AfterMotion` | asked; OPEN goes back to 0 and the mode is gone when it is there and the drag's snap rests (J-7005) | the choice goes back to the one at the open, from where it is; OPEN goes to 0 again from now (today's modes close again from the refusal), a paging drag to that item's page |
//! | `AfterMotionAndAnswer` | as `AfterMotion`, gone once the policy answered too; a group the output shows already asks nothing and the mode closes on it (its choice stays) | as `AfterMotion` |
//!
//! A choice that moves, a close and a refusal drive the mode's values to their new targets at
//! their own time (J-6964; today's modes start their motions at the input), not at the next
//! frame's target time; a drag and the wheel leave their values to the frames (their rate).
//! A closing over the motion starts before the choice's Ask, so that an answer the Ask
//! applies at once (the fallback's, in a primary's stead) finds the mode closing; `AtOnce`
//! asks first (its Ask names the mode, gone once closed: J-6696).
//!
//! **The keyboard while it closes** (judgment-log 142): a mode of windows (`OutputWindows`,
//! `ShownOutputWindows`) that closes over its motion gives the keyboard back to the clients
//! while its closing draws: at a cancel at once (Escape, the opening binding, `close`, a
//! Custom answered `close`, no window left, a batch that forgets it), at the policy's answer
//! to a choice, whatever it is (an allowance, a refusal, the fallback's at the deadline, the
//! chosen window's going: [`State::overview_answered`]), after the activation it answers was
//! carried out; under `AfterMotion` a closing that ends before the answer gives it back at its
//! end ([`Out::GiveInputBack`]), to the window that has the focus then (W8-R2#7 of chapter
//! 151). The keys typed between the choice and the answer wait for it (`app::input`'s hold). Its pointer stays the mode's until the closing ends (the cards are hit, never the
//! windows under them). While it draws, its own opening binding on its output, on the
//! declaration it opened with, turns the same open back (`declared_back`: OPEN on from where
//! it is towards 1, its scene and driven values kept, a new instance, the items gathered
//! again and the choice as at an open); another opening ends it at once
//! ([`End::Superseded`]) and opens, unless that mode could not open now (not held, stopped
//! by the CPU watch, no item on that output, its paths refused): its key is swallowed and
//! the closing draws on. The group sources (the expo, the cube) keep the keyboard until they
//! end.
//!
//! Escape (unless the mode declares the key), the opening binding again, `close` and a
//! Custom answered `close` close it without a choice (the choice goes back as a refusal's, a
//! drag that holds lets go).
//! It ends at once ([`End`]) on the lock, the VT, a device rebuild, its output's going, an
//! output change when its scene's facts say so (CX2-9), the groups it shows changing while
//! the user may choose (a grid's, a row's), a heavy effect of its paths sent back, the CPU
//! watch's stop (warned once; the mode does not open again this session until a reload, a
//! reset or a new revision; J-6649, J-6691) and a downgrade (CX3-5). A saving hot reload or
//! a short disconnect keeps it on the declaration it opened with (`Rc<DeclaredMode>`); a
//! batch that forgets its id closes it first. When the source's items change while it is
//! open, the choice (and the one at the open) stays on its item; one that went gives way to
//! the next one left, as today's switcher's round (`followed`); a window source with none
//! left closes without a choice (today's switchers').
//!
//! **The order while it closes** (judgment-log 142, K2): a mode whose cards fly back (the
//! keyboard's paragraph above) keeps its items in their order at its choice or cancel to the
//! end of its close ([`ItemOrder::Kept`], set where its closing motion starts: before a
//! choice's Ask): the policy's raise of the window chosen, another raise or a window that
//! maps then restack the windows, not the items, so INDEX, CHOICE and COUNT hold still (a
//! window that goes drops out, a new one is not added; ITEM_* follow the windows). Its
//! turn-back gathers them in the source's order again. Once it closes, its choice moves no
//! more (a drag held across the choice lets go and chooses nothing).
//!
//! **DRAW–INPUT seam** (O2 and O3, joined): INPUT keeps the open mode ([`OpenDeclared`]: the
//! mode, its live `Scene`, the open instance, the current [`ModeFrame`]) and exposes
//! [`State::open_declared`]`(output) -> Option<&OpenDeclared>` and
//! [`State::declared_overview_frame_at`]`(output, target) -> Option<&ModeFrame>` (DRAW's
//! call once each frame of the output: the mode moves on, then the frame is evaluated). DRAW
//! draws that frame, keeps its hits (read by [`seam`]'s `declared_hits`) and admits the
//! paths at the open (`State::admit_overview_paths`, all or none).

mod carry;
mod chain;
mod custom;
mod flight;
mod keys;
mod pointer;
mod seam;
pub(super) mod send;
#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

use koke_policy::contract::{Event, OverviewCommand, OverviewCommandKind, OverviewCustom};
use koke_policy::contract::{OverviewModeId, PolicyOutputId};
use koke_time::{Clock as _, MonoTime};
use koke_ui::animate::{Precision, Transition, Velocity};

use self::custom::Customs;
use self::flight::Flights;
use self::keys::DeclaredKey;
use self::pointer::{Dragging, Lift, Press};
use super::cube::declared::DeclaredCube;
use super::declared::check::DeclaredMode;
use super::declared::choice::{Move, index_of, moved, stepped};
use super::declared::facts::{DrawPath, draw_paths, ends_on_output_change};
use super::declared::mode::{Action, Closing, ItemId, Source};
use super::declared::rules::{DragAxis, page_of, snap_motion};
use super::declared::scene::Scene;
use super::machine::{End, Mode, Opened, Out, Phase};
use super::modes::{ItemOrder, ModeFrame, OpenState};
use super::{Choice, ModeKey};
use crate::app::State;
use crate::app::effects::Effect as HeavyEffect;
use crate::app::overview_draw::gate::{Admission, paths_withdrawn};
use crate::app::overview_draw::nodes::Carried;
use crate::app::policy::bridge::{policy_window, window};
use crate::app::policy::remote::ConnectionId;
use crate::input::OutputId;
use crate::input::binding::{BindingSpec, Mods};
use crate::wm::groups::GroupId;

/// How long the policy has to answer a Custom action: today's policy questions' (an
/// activation's, a group switch's: `app::policy::budget`).
const CUSTOM_DEADLINE: Duration = Duration::from_millis(100);
/// How often the input timer moves a mode on while it moves and no frame comes.
const LATE: Duration = Duration::from_millis(50);

/// What carries out an action of the open mode, for the window under the pointer it acts on
/// (`show_under_pointer`'s, a send's `UnderPointer`).
#[derive(Copy, Clone, Debug, PartialEq)]
enum ActedBy {
    /// A key, or a release's or a drag's action: the pointer is read as it acts.
    Key,
    /// A click: the window its press found under the pointer on the GROUP node it pressed, if
    /// any, judged no more at the release (m8-stage5-freeze 1.2, O1).
    Click(Option<crate::wm::WindowId>),
    /// The drop of a lifted window.
    Drop(Lift),
}

/// What a Custom action was on, fixed when it was made.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Window(crate::wm::WindowId),
    Group(GroupId),
    Nothing,
}

/// One open declared mode (the module's seam).
#[derive(Debug)]
pub(crate) struct OpenDeclared {
    pub(crate) id: OverviewModeId,
    pub(crate) mode: Rc<DeclaredMode>,
    pub(crate) output: OutputId,
    /// kokeWM's, new for each open and each turn-back (not 0).
    pub(crate) instance: u32,
    /// The instance it opened with, which a turn-back keeps: what its drawing is kept by.
    pub(crate) opened: u32,
    /// Its live scene: its driven values and its last evaluated frame (J-6689).
    pub(crate) scene: Scene,
    /// The frame evaluated last ([`State::declared_overview_frame_at`]).
    pub(crate) frame: Option<ModeFrame>,
    /// The cube its frames draw, if its mode may be one.
    pub(super) cube: Option<DeclaredCube>,
    /// The draw paths its scene uses, each passed at the open.
    pub(crate) paths: BTreeSet<DrawPath>,
    ends_on_output_change: bool,
    /// The host's revision of its declaration (what `OverviewCustom.revision` carries).
    host_revision: u32,
    /// OPEN: 0 closed .. 1 open.
    open: Transition<f64>,
    /// The trackpad controls OPEN until release or an independent close.
    open_held: bool,
    /// The chosen item, and the one at the open (a refusal's and a cancel's).
    choice: usize,
    initial: usize,
    /// CHOICE_MOTION: on the items' INDEX (a grid's cell numbers: J-6687).
    choice_motion: Transition<f64>,
    /// The item the drag's paging pages from: the one chosen at the open (J-6818).
    page_origin: usize,
    /// The source's items (their stable IDs) and places as last gathered.
    items: Vec<ItemId>,
    places: Vec<(i64, i64)>,
    /// The items when it opened: the count paging pages by, and what a grid or a row's change
    /// is compared to.
    at_open: Vec<ItemId>,
    places_at_open: Vec<(i64, i64)>,
    /// The order it gathers its items in: as at the open (a group row from the group shown
    /// then: J-6710), or, for a mode of windows from its choice or cancel to the end of its
    /// close, the order they had then (judgment-log 142, K2).
    order: ItemOrder,
    /// The opening binding's modifiers (but Shift) a holding mode waits for the release of.
    held: Option<Mods>,
    keys: Vec<DeclaredKey>,
    drag_x: DragAxis,
    drag_y: DragAxis,
    /// The drag's first axis on its way to its snap.
    snap: Option<Transition<f64>>,
    dragging: Option<Dragging>,
    /// A press on a template that declares a `drop`, until its release.
    press: Option<Press>,
    /// The pointer's samples since a window lifted.
    lift_velocity: Velocity,
    /// The windows flying to their tiles.
    flights: Flights,
    /// What the frame evaluated last draws of the windows it carries, nearest first.
    pub(crate) carried: Vec<Carried>,
    wheel: f64,
    customs: Customs<Option<ConnectionId>, Target>,
    /// Its output changed, or its closing turned back, since the frame drawn last: that frame's
    /// hits are of the output before or of the closing, and nothing is hit until the next
    /// frame (J-6853).
    hits_stale: bool,
    /// When the input timer moves it on while it moves: [`LATE`] after its last step
    /// ([`State::declared_step`]), which input that does not step it leaves (M8 R2 F1-7).
    late: Option<MonoTime>,
}

impl OpenDeclared {
    /// The open mode's own state a frame reads at `t`.
    pub(crate) fn state_at(&self, t: MonoTime) -> OpenState {
        OpenState {
            open: self.open.sample(t),
            choice: index_of(&self.places, self.choice),
            choice_motion: self.choice_motion.sample(t),
            drag_x: self
                .snap
                .as_ref()
                .map_or(self.drag_x.value(), |s| s.sample(t)),
            drag_y: self.drag_y.value(),
            wheel: self.wheel,
        }
    }

    /// The chosen item's index.
    #[cfg(test)]
    pub(crate) fn choice(&self) -> usize {
        self.choice
    }

    /// Whether a Custom request waits for the policy's answer.
    #[cfg(test)]
    pub(crate) fn asking(&self) -> bool {
        self.customs.deadline().is_some()
    }

    /// The chosen item.
    pub(crate) fn chosen(&self) -> Option<ItemId> {
        self.items.get(self.choice).copied()
    }

    /// Whether its cards fly back: a mode of windows that closes over its motion (the module's
    /// documentation). Its closing gives the keyboard back before it ends and keeps its items'
    /// order.
    fn flies_back(&self) -> bool {
        matches!(
            self.mode.properties.source,
            Source::OutputWindows | Source::ShownOutputWindows
        ) && self.mode.properties.closing != Closing::AtOnce
    }

    /// Its source's items as gathered again at `now`: the choice and the one at the open stay
    /// on their items (as today's switcher's round), and an item that went gives way to the
    /// next one left (else the first). Of a source of windows, when items went, CHOICE_MOTION
    /// closes up as today's switcher row (`Row::close_up`, J-1261): back at once by those at
    /// or before the choice, its velocity kept, then on to the choice over the open animation
    /// from there; another source's choice that moves goes there at once.
    fn follow_items(&mut self, items: Vec<ItemId>, now: MonoTime) {
        let went = self.items.iter().any(|item| !items.contains(item));
        let gone = (self.items.iter())
            .take(self.choice.saturating_add(1))
            .filter(|item| !items.contains(item))
            .count();
        let choice = followed(&self.items, &items, self.choice);
        self.initial = followed(&self.items, &items, self.initial);
        let to = index_of(&self.places, choice);
        let windows = matches!(
            self.mode.properties.source,
            Source::OutputWindows | Source::ShownOutputWindows
        );
        if went && windows {
            let animation = self.scene.settings().open_animation.clone();
            self.choice_motion = Transition::carry(
                &animation,
                self.choice_motion.sample(now) - gone as f64,
                self.choice_motion.velocity(now),
                to,
                now,
                Precision::Fraction,
            );
        } else if choice != self.choice {
            self.choice_motion = Transition::still(to);
        }
        self.choice = choice;
        self.items = items;
    }

    pub(super) fn hold_open_at(&mut self, progress: f64) {
        self.open = Transition::still(progress);
        self.open_held = true;
    }

    pub(super) fn open_held(&self) -> bool {
        self.open_held
    }

    /// OPEN heads for `to` (0 closed, 1 open) from where it is at `t`: a timed motion starts
    /// still along its curve (today's cube's closing; today's expo's circle starts vertical,
    /// which is the same), a spring at its velocity (the snap's rule).
    pub(super) fn open_heads_for(&mut self, to: f64, t: MonoTime) {
        self.open_held = false;
        let animation = self.scene.settings().open_animation.clone();
        let (value, velocity) = (self.open.sample(t), self.open.velocity(t));
        self.open = snap_motion(&animation, value, velocity, to, t, Precision::Fraction);
    }

    /// A paging drag's first axis heads for the page of the item chosen at the open, nearest
    /// where it is now, by the snap's motion from `t` (a refusal's and a cancel's way back).
    fn page_back(&mut self, t: MonoTime) {
        self.page_to(self.initial, t);
    }

    /// A paging drag's first axis heads for the page of item `index`, nearest where it is now,
    /// by the snap's motion from `t`; nothing for an item the open did not have or a drag that
    /// does not page.
    fn page_to(&mut self, index: usize, t: MonoTime) {
        let Some(drag) = &self.mode.drag else {
            return;
        };
        let item =
            (self.items.get(index)).and_then(|item| self.at_open.iter().position(|i| i == item));
        let x = self
            .snap
            .as_ref()
            .map_or(self.drag_x.value(), |s| s.sample(t));
        let Some(to) =
            item.and_then(|item| page_of(item, x, drag.snap, self.at_open.len(), self.page_origin))
        else {
            return;
        };
        let animation = self.scene.settings().snap_animation.clone();
        self.snap = Some(snap_motion(&animation, x, 0.0, to, t, Precision::Fraction));
        self.drag_x = DragAxis::new(to, None);
    }

    /// Whether it moves at `t` of its own (its motions and flights; the driven values are the
    /// frames').
    fn moving(&self, t: MonoTime) -> bool {
        !self.open.is_done(t)
            || !self.choice_motion.is_done(t)
            || self.snap.as_ref().is_some_and(|s| !s.is_done(t))
            || self.flights.moving(t)
    }
}

/// The drag axes of `mode` as an open (or a turn-back) starts them: both at 0, the second
/// with the drag's edge, if it declares a drag.
fn drag_axes(mode: &DeclaredMode) -> (DragAxis, DragAxis) {
    let edge_y = mode.drag.as_ref().and_then(|drag| drag.edge_y);
    (DragAxis::new(0.0, None), DragAxis::new(0.0, edge_y))
}

/// Where a declared mode opens from.
#[derive(Clone, Debug, Default)]
pub(crate) struct Opening {
    /// The key that opened it: its binding closes it when pressed again, and the mode takes it
    /// as one of its keys at once (a switcher's Alt+Tab steps).
    pub(crate) key: Option<ModeKey>,
    pub(crate) toggle: Option<BindingSpec>,
    /// The pointer's entry: its button is down, and the drag holds.
    pub(crate) pointer: bool,
}

impl State {
    /// The declared mode open on `output`, if one is.
    pub(crate) fn open_declared(&self, output: OutputId) -> Option<&OpenDeclared> {
        self.overview
            .declared
            .as_ref()
            .filter(|open| open.output == output)
    }

    /// The id of the declared mode shown, if one is.
    pub(crate) fn declared_mode_shown(&self) -> Option<OverviewModeId> {
        self.overview.declared.as_ref().map(|open| open.id)
    }

    /// Whether declared mode `id`, held, would show an item on `output` now (its source
    /// gathers one there).
    pub(crate) fn declared_mode_has_items(&mut self, id: OverviewModeId, output: OutputId) -> bool {
        self.follow_declared_overviews();
        let Some(mode) = self.declared_overviews.held(id).map(Rc::clone) else {
            return false;
        };
        let order = self.declared_opening_order(&mode, output);
        self.declared_items(&mode, output, &order)
            .is_some_and(|(items, _)| !items.is_empty())
    }

    /// Whether [`Self::open_declared_mode`] would open mode `id` on `output`, were nothing else
    /// shown and the session not locked.
    pub(super) fn declared_mode_could_open(
        &mut self,
        id: OverviewModeId,
        output: OutputId,
    ) -> bool {
        self.follow_declared_overviews();
        let Some(mode) = self.declared_overviews.held(id).map(Rc::clone) else {
            return false;
        };
        let paths = draw_paths(mode.properties.source, &mode.templates);
        self.declared_overviews.may_open(&mode)
            && self.overview_paths_may_run(&paths)
            && self.declared_mode_has_items(id, output)
    }

    /// The order `mode`'s items are gathered in when it opens on `output`: a group row from the
    /// group shown there (J-6710), the other sources' own.
    fn declared_opening_order(&self, mode: &DeclaredMode, output: OutputId) -> ItemOrder {
        match self.windows.shown_group(output) {
            Some(shown) if mode.properties.source == Source::GroupRow => ItemOrder::RowFrom(shown),
            _ => ItemOrder::Source,
        }
    }

    /// Opens declared mode `id` on `output` from `opening` (the module's table): nothing while
    /// the screen is locked or a pick owns the input, on an output that is not there, for a
    /// mode kokeWM does not hold, one the CPU watch stopped, a source with no item, or paths
    /// the gate does not admit. The same mode's key closes it, another mode's is swallowed.
    /// Whether it opened.
    pub(crate) fn open_declared_mode(
        &mut self,
        id: OverviewModeId,
        output: OutputId,
        opening: Opening,
    ) -> bool {
        if self.session_locked()
            || self.screenshot_owns_input()
            || self.outputs.get(output).is_none()
        {
            return false;
        }
        if self.overview_shown().is_some() {
            match self.overview.machine.open(Mode::Declared(id.0), output).0 {
                Opened::Again => self.cancel_overview(),
                Opened::Leaving => return self.declared_open_while_leaving(id, output, opening),
                Opened::Busy | Opened::Yes => {}
            }
            return false;
        }
        self.follow_declared_overviews();
        let Some(mode) = self.declared_overviews.held(id).map(Rc::clone) else {
            return false;
        };
        if !self.declared_overviews.may_open(&mode) {
            tracing::debug!(
                id = id.0,
                "a declared mode the CPU watch stopped does not open"
            );
            return false;
        }
        let shown = self.windows.shown_group(output);
        let order = self.declared_opening_order(&mode, output);
        let Some((items, places)) = self.declared_items(&mode, output, &order) else {
            return false;
        };
        if items.is_empty() {
            tracing::debug!(id = id.0, "a declared mode with no item does not open");
            return false;
        }
        let items: Vec<ItemId> = items.iter().map(|item| item.id).collect();
        let paths = draw_paths(mode.properties.source, &mode.templates);
        let now = self.clock.now();
        if self.admit_overview_paths(&paths, now) != Admission::Admitted {
            return false;
        }
        let initial = initial_choice(&items, shown, self.windows.focus().map(policy_window));
        let host_revision = self
            .overview_declarations()
            .0
            .mode(id)
            .map_or(0, |d| d.revision);
        let scene = Scene::open(Rc::clone(&mode), &self.config_now());
        let settings = scene.settings().clone();
        let cube = DeclaredCube::of(&mode, self.config().effects.cube);
        let held = self.held_for(&mode);
        let keys = self.declared_keys(&mode);
        let (drag_x, drag_y) = drag_axes(&mode);
        self.overview.instances = self.overview.instances.checked_add(1).unwrap_or(1);
        let open = OpenDeclared {
            id,
            ends_on_output_change: ends_on_output_change(&mode.templates),
            mode,
            output,
            instance: self.overview.instances,
            opened: self.overview.instances,
            scene,
            frame: None,
            cube,
            paths,
            host_revision,
            open: Transition::new(
                &settings.open_animation,
                0.0,
                0.0,
                1.0,
                now,
                Precision::Fraction,
            ),
            open_held: false,
            choice: initial,
            initial,
            choice_motion: Transition::still(index_of(&places, initial)),
            page_origin: initial,
            at_open: items.clone(),
            places_at_open: places.clone(),
            items,
            places,
            order,
            held,
            keys,
            drag_x,
            drag_y,
            snap: None,
            dragging: None,
            press: None,
            lift_velocity: Velocity::new(),
            flights: Flights::default(),
            carried: Vec::new(),
            wheel: 0.0,
            customs: Customs::default(),
            hits_stale: false,
            late: now.checked_add(LATE),
        };
        let mode_cost = open.mode.total_cost;
        let (opened, outs) = self.overview.machine.open(Mode::Declared(id.0), output);
        if opened != Opened::Yes {
            return false;
        }
        tracing::debug!(
            id = id.0,
            ?output,
            cost = mode_cost,
            "a declared overview mode opens"
        );
        self.overview.toggle = opening.toggle;
        self.overview.declared = Some(open);
        self.overview_did(outs);
        self.declared_opening_goes_on(&opening, now);
        true
    }

    /// The opening binding's modifiers (but Shift) holding `mode` waits for the release of,
    /// if it holds them.
    fn held_for(&self, mode: &DeclaredMode) -> Option<Mods> {
        (mode.properties.holds_modifiers)
            .then(|| self.held_modifiers())
            .map(|m| Mods { shift: false, ..m })
            .filter(|m| m.ctrl || m.alt || m.logo)
    }

    /// The open mode, which just took the input from `opening` at `now`, goes on from it: the
    /// pointer's entry starts its drag, the mode moves on, and the opening key is one of its
    /// keys; where that key moved the choice is where the mode opens (today's switcher opens
    /// on the round's step), not a slide to it.
    fn declared_opening_goes_on(&mut self, opening: &Opening, now: MonoTime) {
        if opening.pointer {
            self.declared_drag_starts(true);
        }
        self.declared_step(now);
        if let Some(key) = &opening.key {
            self.declared_key_taken(key);
            if let Some(open) = &mut self.overview.declared {
                open.choice_motion = Transition::still(index_of(&open.places, open.choice));
            }
        }
        self.redraw_moved();
    }

    /// Declared mode `id` is to open on `output` from `opening` while the open mode's closing
    /// draws with the keyboard given back (the module's documentation): the same mode on the
    /// same output, on the declaration it opened with, turns back; another ends the closing at
    /// once and opens. Nothing changes when the mode could not open now (it is not held, the
    /// CPU watch stopped it, its source has no item there, its paths' gate refuses them): the
    /// key is swallowed and the closing draws on. Whether a mode opens.
    fn declared_open_while_leaving(
        &mut self,
        id: OverviewModeId,
        output: OutputId,
        opening: Opening,
    ) -> bool {
        self.follow_declared_overviews();
        let Some(mode) = self.declared_overviews.held(id).map(Rc::clone) else {
            return false;
        };
        let order = self.declared_opening_order(&mode, output);
        let paths = draw_paths(mode.properties.source, &mode.templates);
        let gathered = (self.declared_items(&mode, output, &order))
            .filter(|(items, _)| !items.is_empty())
            .filter(|_| {
                self.declared_overviews.may_open(&mode) && self.overview_paths_may_run(&paths)
            });
        let Some((items, places)) = gathered else {
            tracing::debug!(
                id = id.0,
                "a declared mode that cannot open now: the closing draws on"
            );
            return false;
        };
        let same = (self.overview.declared.as_ref()).is_some_and(|open| {
            open.id == id && open.output == output && Rc::ptr_eq(&open.mode, &mode)
        });
        if same {
            let items = items.iter().map(|item| item.id).collect();
            self.declared_back(&opening, order, items, places);
            return true;
        }
        self.end_overview(End::Superseded);
        self.open_declared_mode(id, output, opening)
    }

    /// The open mode's closing, which gave the keyboard back, turns back into its opening
    /// (its own binding again: QK3): it takes the keyboard again, OPEN heads for 1 from where
    /// it is at its velocity, its scene (the driven values and their velocities) and its last
    /// frame stay, and it is a new instance (the closing's Custom answers and its last frame's
    /// hits are dropped; its drawing stays). Its items are gathered again in `order`, as at an
    /// open (`items` and `places`: its kept order is let go), the choice and the drag are as at
    /// an open, and the opening key is taken.
    fn declared_back(
        &mut self,
        opening: &Opening,
        order: ItemOrder,
        items: Vec<ItemId>,
        places: Vec<(i64, i64)>,
    ) {
        let now = self.clock.now();
        // The keyboard comes back at a cancel, at the answer to a choice or at the end of an
        // `AfterMotion` closing before it, and the input waits for that answer: no choice
        // awaits one now.
        debug_assert!(self.overview.asked.is_none(), "a choice awaits its answer");
        self.overview.asked = None;
        let outs = self.overview.machine.take_input_back();
        self.overview.toggle = opening.toggle;
        self.overview.instances = self.overview.instances.checked_add(1).unwrap_or(1);
        let instance = self.overview.instances;
        let Some((mode, output)) =
            (self.overview.declared.as_ref()).map(|open| (Rc::clone(&open.mode), open.output))
        else {
            return;
        };
        let shown = self.windows.shown_group(output);
        let focus = self.windows.focus().map(policy_window);
        let held = self.held_for(&mode);
        let Some(open) = &mut self.overview.declared else {
            return;
        };
        let initial = initial_choice(&items, shown, focus);
        open.instance = instance;
        open.customs.lapse();
        open.open_heads_for(1.0, now);
        open.choice = initial;
        open.initial = initial;
        open.page_origin = initial;
        open.choice_motion = Transition::still(index_of(&places, initial));
        open.at_open = items.clone();
        open.places_at_open = places.clone();
        open.items = items;
        open.places = places;
        open.order = order;
        open.held = held;
        // Its drag starts as an open's (part 1's F4 of judgment-log 142.10): DRAG_X and a
        // running snap were measured from the closing's paging origin.
        (open.drag_x, open.drag_y) = drag_axes(&mode);
        open.snap = None;
        open.wheel = 0.0;
        open.lift_velocity = Velocity::new();
        open.press = None;
        open.dragging = None;
        open.flights.clear();
        open.carried.clear();
        open.hits_stale = true;
        tracing::debug!(
            id = open.id.0,
            instance,
            "a declared mode's closing turns back"
        );
        self.overview_did(outs);
        self.declared_opening_goes_on(opening, now);
    }

    /// Moves the open declared mode on at `t`: active once its opening ended; gone once its
    /// closing did and the drag's snap rests (a spring's OPEN can rest long before a refusal's
    /// way back to the page: J-7005; today's cube waits for its whole pose), and the policy
    /// answered (`AfterMotionAndAnswer`); a Custom request whose deadline passed by now lapses
    /// (the mode takes input again). `t` may be a frame's target, ahead of now: a request
    /// lapses by the clock, never early (CX11-1).
    pub(crate) fn declared_step(&mut self, t: MonoTime) {
        let now = self.clock.now();
        let Some(open) = &mut self.overview.declared else {
            return;
        };
        open.late = now.checked_add(LATE);
        if open.customs.expire(now) {
            tracing::debug!(
                id = open.id.0,
                "the policy did not answer a Custom action in time"
            );
        }
        let done = !open.open_held && open.open.is_done(t);
        let snapped = open.snap.as_ref().is_none_or(|s| s.is_done(t));
        let waits_answer = open.mode.properties.closing == Closing::AfterMotionAndAnswer
            && self.overview.asked.is_some();
        match self.overview.machine.phase() {
            Phase::Opening if done => self.overview.machine.opened(),
            Phase::Closing(_) if done && snapped && !waits_answer => {
                let outs = self.overview.machine.closed();
                self.overview_did(outs);
            }
            _ => {}
        }
    }

    /// The open declared mode's frame on `output` for the frame of `target` (the render
    /// path's call; the module's seam): the mode first moves on, then its live scene is
    /// evaluated from the world as it is; `None` when no declared mode shows there. A frame
    /// the CPU watch stops the mode at ends it for the budget (warned once).
    pub(crate) fn declared_overview_frame_at(
        &mut self,
        output: OutputId,
        target: MonoTime,
    ) -> Option<&ModeFrame> {
        self.open_declared(output)?;
        self.declared_step(target);
        // The choice follows its item before the frame reads it (a window that came or went
        // since moves the items' indices).
        self.declared_items_now();
        let mut open = self.overview.declared.take()?;
        open.hits_stale = false;
        let state = open.state_at(target);
        let evaluated =
            self.evaluate_declared(&mut open.scene, output, &state, &open.order, target);
        let mut stopped = false;
        if let Some((mut frame, stop)) = evaluated {
            open.follow_items(frame.items.iter().map(|item| item.id).collect(), target);
            if let Some(cube) = &mut open.cube
                && let Some(out) = self.output_frame(output)
            {
                cube.follow(out.physical_size(), &state, &frame);
                if let Some(faces) = cube.bent() {
                    frame.bend(faces);
                }
            }
            open.frame = Some(frame);
            stopped = stop.is_some();
        }
        open.carried = self.declared_carried(&mut open, target);
        let moving = open.moving(target) || !open.scene.values_rest(target);
        self.overview.declared = Some(open);
        self.overview.moving = moving;
        self.overview.drawn_at = Some(target);
        if stopped {
            self.end_overview(End::CpuBudget);
            self.follow_switcher_keys();
            return None;
        }
        self.overview.declared.as_ref()?.frame.as_ref()
    }

    /// Gathers the open mode's items again from the world as it is now (an input acts on
    /// what is there).
    fn declared_items_now(&mut self) {
        let now = self.clock.now();
        let Some(open) = &self.overview.declared else {
            return;
        };
        let gathered = self.declared_items(&open.mode, open.output, &open.order);
        if let (Some((items, places)), Some(open)) = (gathered, &mut self.overview.declared) {
            // The places first: a choice that moves takes its INDEX from the items now.
            open.places = places;
            open.follow_items(items.iter().map(|item| item.id).collect(), now);
        }
    }

    /// The windows changed while the declared mode is open: its items follow, and a window
    /// source with none left closes it without a choice (today's switchers' rule: CP-M4-3
    /// Q3-4, J-1261). Its frame reads the windows, so it asks for one itself (J-6977).
    pub(super) fn declared_windows_changed(&mut self) {
        self.declared_items_now();
        let gone = (self.overview.declared.as_ref())
            .and_then(|open| open.press)
            .and_then(|press| press.window())
            .filter(|&w| !self.windows.is_mapped(w));
        if let (Some(w), Some(open)) = (gone, &mut self.overview.declared) {
            tracing::debug!(window = ?w, "the window a declared mode's press holds went: dropped");
            open.press = None;
        }
        let Some(open) = &self.overview.declared else {
            return;
        };
        let windows = matches!(
            open.mode.properties.source,
            Source::OutputWindows | Source::ShownOutputWindows
        );
        if windows
            && open.items.is_empty()
            && matches!(self.overview_phase(), Phase::Opening | Phase::Active)
        {
            tracing::debug!(id = open.id.0, "no window left: the declared mode closes");
            self.cancel_overview();
        }
        self.redraw_moved();
    }

    /// The choice moves by `by` (an input of the mode).
    fn declared_move(&mut self, by: Move) {
        self.declared_items_now();
        let Some(open) = &self.overview.declared else {
            return;
        };
        let to = match by {
            Move::Step(n) => {
                let of = |item: &ItemId| match *item {
                    ItemId::Window(w) => Some(window(w)),
                    ItemId::Group(_) => None,
                };
                let round: Vec<_> = open.items.iter().filter_map(of).collect();
                let passed = self.passed_over(&round);
                stepped(open.choice, n, open.items.len(), |i| {
                    of(&open.items[i]).is_some_and(|w| passed.contains(&w))
                })
            }
            Move::Number(_) | Move::Direction(_) => moved(open.choice, by, &open.places),
        };
        if let Some(to) = to {
            self.declared_choose_item(to);
        }
    }

    /// Item `index` becomes the choice; CHOICE_MOTION heads for it from where it is. Nothing
    /// once the mode closes: its choice is made (a drag held across it lets go and chooses
    /// nothing).
    fn declared_choose_item(&mut self, index: usize) {
        let now = self.clock.now();
        let may_choose = matches!(self.overview_phase(), Phase::Opening | Phase::Active);
        let Some(open) = &mut self.overview.declared else {
            return;
        };
        if !may_choose || index == open.choice || index >= open.items.len() {
            return;
        }
        open.choice = index;
        let animation = open.scene.settings().open_animation.clone();
        let to = index_of(&open.places, index);
        open.choice_motion
            .retarget(&animation, to, now, Precision::Fraction);
        self.declared_retarget();
        self.redraw_moved();
    }

    /// The open mode's driven values head for their targets as an input just left them, from
    /// the input's time, not the next frame's (J-6964).
    fn declared_retarget(&mut self) {
        let now = self.clock.now();
        let Some(mut open) = self.overview.declared.take() else {
            return;
        };
        let state = open.state_at(now);
        self.retarget_declared(&mut open.scene, open.output, &state, &open.order, now);
        self.overview.declared = Some(open);
    }

    /// Carries out `action` of the open mode on its choice, as `by` carries it out.
    fn declared_action(&mut self, action: Action, by: ActedBy) {
        if !matches!(self.overview_phase(), Phase::Opening | Phase::Active) {
            return;
        }
        match action {
            Action::ShowGroup => self.declared_show(false, None),
            Action::ShowWindow => self.declared_show(true, None),
            Action::ShowUnderPointer => {
                let under = match by {
                    ActedBy::Click(pressed) => pressed,
                    ActedBy::Key | ActedBy::Drop(_) => None,
                };
                self.declared_show(false, Some(under));
            }
            Action::Close => self.cancel_overview(),
            Action::Custom(n) => self.declared_custom(n),
            Action::Send(send) => self.declared_send(send, by),
            Action::Step(_) | Action::Number(_) | Action::Direction(_) => {
                if let Some(by) = Move::of(action) {
                    self.declared_move(by);
                }
            }
        }
    }

    /// Shows the chosen item: its window (`window`) or its group; `under`: a click under the
    /// pointer, which shows the window there if any, else the item as its view has it.
    fn declared_show(&mut self, window_wanted: bool, under: Option<Option<crate::wm::WindowId>>) {
        self.declared_items_now();
        let Some(open) = &self.overview.declared else {
            return;
        };
        if open.items.is_empty() {
            // Nothing is left to show (today's switchers close without a choice).
            self.cancel_overview();
            return;
        }
        let output = open.output;
        let picked = open.mode.properties.window_source;
        let choice = match (under, open.chosen()) {
            (Some(Some(w)), _) => Some(Choice::Window { window: w, picked }),
            (_, Some(ItemId::Group(group))) if !window_wanted || under.is_some() => {
                Some(Choice::Group { output, group })
            }
            (_, Some(ItemId::Window(w))) if window_wanted || under.is_some() => {
                Some(Choice::Window {
                    window: window(w),
                    picked,
                })
            }
            _ => None,
        };
        if let Some(choice) = choice {
            self.declared_ask(choice);
        }
    }

    /// The user chose `choice` in the open mode: it is asked of the policy and the mode closes
    /// by its closing (the module's table).
    fn declared_ask(&mut self, choice: Choice) {
        let Some(open) = &self.overview.declared else {
            return;
        };
        let closing = open.mode.properties.closing;
        let shows_already = matches!(choice, Choice::Group { output, group }
            if self.windows.shown_group(output) == Some(group));
        if closing == Closing::AfterMotionAndAnswer && shows_already {
            // Nothing to ask: it closes on the chosen group, not back to the one at the open
            // (the policy may have shown another group meanwhile: today's cube stays on it).
            self.overview.machine.cancel();
            if let Some(open) = &mut self.overview.declared {
                open.customs.lapse();
            }
            self.declared_closes();
            return;
        }
        let outs = self.overview.machine.choose(choice);
        if outs.is_empty() {
            return;
        }
        if let Some(open) = &mut self.overview.declared {
            open.customs.lapse();
        }
        self.overview.asked = Some(choice);
        self.declared_closes_on_choice(outs);
    }

    /// The tests' choice `choice` of the open mode, asked and not answered yet (the policy
    /// is not told): the mode closes by its closing as a key's or a click's choice does.
    #[cfg(test)]
    pub(crate) fn declared_ask_unanswered(&mut self, choice: Choice) {
        let outs = self.overview.machine.choose(choice);
        assert!(!outs.is_empty(), "the mode takes the choice");
        self.overview.asked = Some(choice);
        self.declared_closes_on_choice(Vec::new());
    }

    /// The open mode closes on the choice just made, `ask` asking it of the policy (the
    /// module's table): one that closes at once after the Ask, the others with their closing
    /// motion started before it. The keyboard stays the mode's until the answer
    /// ([`State::overview_answered`]).
    fn declared_closes_on_choice(&mut self, ask: Vec<Out<Choice>>) {
        let at_once = (self.overview.declared.as_ref())
            .is_some_and(|open| open.mode.properties.closing == Closing::AtOnce);
        if at_once {
            self.overview_did(ask);
            self.declared_closes();
            return;
        }
        self.declared_closing_motion();
        self.overview_did(ask);
        let now = self.clock.now();
        self.declared_step(now);
        self.redraw_moved();
    }

    /// The open mode closes without a choice (a cancel), or once its choice is asked when it
    /// closes at once: at once, or over its closing motion; a mode of windows closing over its
    /// motion gives the keyboard back now (the module's documentation).
    fn declared_closes(&mut self) {
        let Some(open) = &self.overview.declared else {
            return;
        };
        if open.mode.properties.closing == Closing::AtOnce {
            let outs = self.overview.machine.closed();
            self.overview_did(outs);
            return;
        }
        self.declared_closing_motion();
        let now = self.clock.now();
        self.declared_step(now);
        self.declared_lets_keyboard_go();
        self.redraw_moved();
    }

    /// The open mode's closing motion starts now: its press, flights and carried windows go,
    /// OPEN heads for 0 from where it is, and its driven values for their targets. A mode
    /// whose cards fly back keeps its items in their order now to the end of its close (the
    /// module's documentation): before a choice's Ask, so that an answer it applies at once
    /// finds them kept.
    fn declared_closing_motion(&mut self) {
        let now = self.clock.now();
        let Some(open) = &mut self.overview.declared else {
            return;
        };
        if open.flies_back() {
            open.order = ItemOrder::Kept(open.items.clone());
        }
        open.press = None;
        open.flights.clear();
        open.carried.clear();
        open.open_heads_for(0.0, now);
        self.declared_retarget();
    }

    /// Whether the open declared mode is a mode of windows: the input waits for the answer to a
    /// switch of a group it asks for (its send's `follow`), as for its choice of a window
    /// (M8 R2 F1-2).
    pub(super) fn declared_of_windows(&self) -> bool {
        (self.overview.declared.as_ref()).is_some_and(|open| {
            matches!(
                open.mode.properties.source,
                Source::OutputWindows | Source::ShownOutputWindows
            )
        })
    }

    /// A closing mode of windows that closes over its motion gives the keyboard back now, if
    /// it still has it (a cancel; the policy's answer to its choice: the module's
    /// documentation).
    pub(super) fn declared_lets_keyboard_go(&mut self) {
        let lets = (self.overview.declared.as_ref()).is_some_and(OpenDeclared::flies_back);
        if lets {
            let outs = self.overview.machine.let_keyboard_go();
            self.overview_did(outs);
        }
    }

    /// The open mode closes without a choice (Escape, its key again, `close`): its choice goes
    /// back to the one at the open.
    pub(super) fn cancel_declared(&mut self) {
        self.overview.machine.cancel();
        if let Some(open) = &mut self.overview.declared {
            open.customs.lapse();
        }
        self.declared_choice_back();
        self.declared_closes();
    }

    /// The policy refused the choice asked: the mode closes back from where it is (its
    /// closing motion again from now, as today's modes), its choice to the one at the open.
    pub(super) fn declared_refused(&mut self) {
        self.overview.machine.denied();
        self.declared_choice_back();
        let now = self.clock.now();
        if let Some(open) = &mut self.overview.declared {
            open.open_heads_for(0.0, now);
        }
        self.declared_retarget();
        self.declared_step(now);
    }

    /// The choice goes back to the one at the open; a drag that holds lets go, and a paging
    /// drag's first axis goes back to that item's page (today's cube's `cube_back`).
    fn declared_choice_back(&mut self) {
        let now = self.clock.now();
        if let Some(open) = &mut self.overview.declared {
            open.choice = open.initial;
            let animation = open.scene.settings().open_animation.clone();
            let to = index_of(&open.places, open.initial);
            open.choice_motion
                .retarget(&animation, to, now, Precision::Fraction);
            open.dragging = None;
            open.press = None;
            open.page_back(now);
        }
    }

    /// A Custom action `action`: the policy is asked (`Event::OverviewCustom`) on the choice
    /// as it is now, with a new request number; the scene stays as it is until the answer or
    /// the deadline. Nothing without a host of the fourth stage (no other can answer).
    fn declared_custom(&mut self, action: u32) {
        if self.policy_host_version().is_none_or(|v| v < 4) {
            tracing::debug!(action, "a Custom action with no host of the fourth stage");
            return;
        }
        self.declared_items_now();
        let connection = self.policy_connection();
        let now = self.clock.now();
        let Some(open) = &mut self.overview.declared else {
            return;
        };
        let (target, window, group) = match open.chosen() {
            Some(ItemId::Window(w)) => (Target::Window(window(w)), Some(w), None),
            Some(ItemId::Group(g)) => (
                Target::Group(g),
                None,
                Some(koke_policy::contract::GroupId(g.0)),
            ),
            None => (Target::Nothing, None, None),
        };
        let deadline = now.checked_add(CUSTOM_DEADLINE).unwrap_or(now);
        let request = open.customs.ask(connection, target, deadline);
        let custom = OverviewCustom {
            mode: open.id,
            action,
            window,
            group,
            output: PolicyOutputId(open.output.0),
            revision: open.host_revision,
            instance: open.instance,
            request,
        };
        self.tell_policy_event(Event::OverviewCustom(custom));
    }

    /// The policy's answer to a Custom action (`OverviewCommand`): applied once when the
    /// connection, the mode, the instance and the request match the one outstanding;
    /// dropped otherwise. `choose` chooses the target fixed at the Custom (nothing if it went:
    /// the mode takes input again).
    pub(crate) fn overview_answer(&mut self, command: OverviewCommand) {
        let connection = self.policy_connection();
        let now = self.clock.now();
        let target = self.overview.declared.as_mut().and_then(|open| {
            (open.id == command.mode && open.instance == command.instance)
                .then(|| open.customs.answer(connection, command.request, now))
                .flatten()
        });
        let Some(target) = target else {
            tracing::debug!(
                mode = command.mode.0,
                instance = command.instance,
                request = command.request,
                "an overview answer to no Custom action outstanding: dropped"
            );
            return;
        };
        if !matches!(self.overview_phase(), Phase::Opening | Phase::Active) {
            return;
        }
        match command.kind {
            OverviewCommandKind::Close => self.cancel_overview(),
            OverviewCommandKind::Choose => {
                let Some(open) = &self.overview.declared else {
                    return;
                };
                let output = open.output;
                let picked = open.mode.properties.window_source;
                let choice = match target {
                    Target::Window(w) if self.windows.is_mapped(w) => {
                        Some(Choice::Window { window: w, picked })
                    }
                    Target::Group(group)
                        if self
                            .windows
                            .group_row(output)
                            .is_some_and(|(row, _)| row.contains(&group))
                            || self
                                .windows
                                .group_cells(output)
                                .iter()
                                .any(|&(g, _)| g == group) =>
                    {
                        Some(Choice::Group { output, group })
                    }
                    _ => None,
                };
                match choice {
                    Some(choice) => self.declared_ask(choice),
                    None => tracing::debug!("the Custom action's target went: nothing chosen"),
                }
            }
        }
    }

    /// The connection to the policy host changed (gone, or another): the Custom requests
    /// outstanding lapse, and the mode takes input again; it stays open on its declaration.
    pub(crate) fn overview_connection_changed(&mut self) {
        if let Some(open) = &mut self.overview.declared {
            open.customs.lapse();
        }
    }

    /// The policy's declarations went to a lower stage or to kokeWM's own (GiveUp, a manual
    /// hand-over, a host of the second or third stage welcomed): an open declared mode ends
    /// at once, its input given back, and its Custom requests lapse (an answer from the old
    /// connection is dropped; CX3-5).
    pub(crate) fn overview_downgraded(&mut self) {
        if self.overview.declared.is_some() {
            self.overview.asked = None;
            self.end_overview(End::Downgraded);
        }
    }

    /// The declared set changed: an open mode whose id it no longer holds closes first (the
    /// freeze's "no body: forgotten, an open one closes first").
    pub(crate) fn overview_declared_set_changed(&mut self) {
        let Some(id) = self.declared_mode_shown() else {
            return;
        };
        let held = self
            .overview_declarations()
            .0
            .mode(id)
            .is_some_and(|d| d.body.is_some());
        if !held && matches!(self.overview_phase(), Phase::Opening | Phase::Active) {
            self.cancel_overview();
        }
    }

    /// Whether the open declared mode ends when its output changes (its scene's facts).
    pub(super) fn declared_ends_on_output_change(&self, output: OutputId) -> bool {
        self.open_declared(output)
            .is_some_and(|open| open.ends_on_output_change)
    }

    /// `output` changed and the declared mode open on it goes on (the windows in place
    /// alone): the frame drawn last is hit no more until the next one (J-6853).
    pub(super) fn declared_output_changed(&mut self, output: OutputId) {
        if let Some(open) = (self.overview.declared.as_mut()).filter(|open| open.output == output) {
            open.hits_stale = true;
        }
    }

    /// Whether the groups the open declared mode shows are no longer its output's (a grid's
    /// cells, a row's groups).
    pub(super) fn declared_groups_gone(&mut self) -> bool {
        let Some(open) = &self.overview.declared else {
            return false;
        };
        if !matches!(
            open.mode.properties.source,
            Source::GroupGrid | Source::GroupRow
        ) {
            return false;
        }
        let (items, places) = (open.at_open.clone(), open.places_at_open.clone());
        let mode = Rc::clone(&open.mode);
        let (output, order) = (open.output, open.order.clone());
        let now = self.declared_items(&mode, output, &order);
        now.is_none_or(|(now, now_places)| {
            now.iter().map(|i| i.id).collect::<Vec<_>>() != items || now_places != places
        })
    }

    /// Whether the budget took back one of the paths the open declared mode draws with
    /// among `withdrawn`.
    pub(super) fn declared_paths_withdrawn(&self, withdrawn: &[HeavyEffect]) -> bool {
        self.overview
            .declared
            .as_ref()
            .is_some_and(|open| paths_withdrawn(&open.paths, withdrawn))
    }

    /// Whether the open declared mode on `output` shows its group switch itself
    /// (`ShowsGroupSwitch`: the switch does not slide there).
    pub(crate) fn declared_shows_group_switch(&self, output: OutputId) -> bool {
        self.open_declared(output)
            .is_some_and(|open| open.mode.properties.shows_group_switch)
    }

    /// When the input timer moves the open mode on: while it moves, opens or closes, [`LATE`]
    /// after its last step when no frame steps it sooner (an opening whose motion ended since
    /// becomes active at that step: W8-R2#9); a Custom request's deadline.
    pub(super) fn declared_deadline(&self) -> Option<MonoTime> {
        let open = self.overview.declared.as_ref()?;
        let now = self.clock.now();
        let stepping =
            !open.open_held && matches!(self.overview_phase(), Phase::Opening | Phase::Closing(_));
        let moving = (open.moving(now) || stepping)
            .then_some(open.late)
            .flatten();
        [moving, open.customs.deadline()]
            .into_iter()
            .flatten()
            .min()
    }

    /// What the open declared mode's frame on `output` for `t` hands its programs, from its
    /// items as last gathered (a frame gathers them again first).
    #[cfg(test)]
    pub(crate) fn declared_frame_reads(
        &self,
        output: OutputId,
        t: MonoTime,
    ) -> Option<super::modes::FrameReads> {
        let open = self.open_declared(output)?;
        self.frame_reads(&open.mode, output, &open.state_at(t), &open.order)
    }

    /// The open declared mode's instance, if one shows.
    #[cfg(test)]
    pub(crate) fn declared_open_instance(&self) -> Option<u32> {
        self.overview.declared.as_ref().map(|open| open.instance)
    }
}

/// Where index `at` of `old` is in `new`: its item's index, else (it went) the number of the
/// items before it that are left when one follows them, else the first (the rule of today's
/// switcher's round, `Round::retain`).
fn followed(old: &[ItemId], new: &[ItemId], at: usize) -> usize {
    let Some(item) = old.get(at) else {
        return at.min(new.len().saturating_sub(1));
    };
    if let Some(index) = new.iter().position(|i| i == item) {
        return index;
    }
    let before = old[..at].iter().filter(|i| new.contains(i)).count();
    if before < new.len() { before } else { 0 }
}

/// The item chosen when a mode opens: the group the output shows (a group row starts there:
/// its first), else the focused window, else the first.
fn initial_choice(
    items: &[ItemId],
    shown: Option<GroupId>,
    focus: Option<koke_policy::contract::PolicyWindowId>,
) -> usize {
    items
        .iter()
        .position(|&item| match item {
            ItemId::Group(g) => Some(g) == shown,
            ItemId::Window(w) => Some(w) == focus,
        })
        .unwrap_or(0)
}
