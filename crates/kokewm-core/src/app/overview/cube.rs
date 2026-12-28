// SPDX-License-Identifier: GPL-3.0-or-later
//! Wayfire's cube (m4-plan E12; ADR-027 decision 9): the groups of a row
//! of an output's grid on the faces of a cube (a prism of as many faces as the row has
//! groups), from Wayfire's values (`[effects.cube]`: `zoom = 0.1`, `light = true`,
//! `initial_animation = 350ms circle`, `speed_spin_horiz` and `speed_spin_vert` 0.02,
//! `speed_zoom = 0.07`, `background = #1A1A1AFF`).
//!
//! - **Opens** with Alt, Ctrl and the left button over an output whose group has a cell on
//!   a row of two groups or more (Wayfire's binding, fixed as wrot's and annotate's are:
//!   J-1170), through its trial ([`Effects::admit`](crate::app::effects::Effects::admit));
//!   a press it does not let open is swallowed. It moves back from where the face shown
//!   fills the output over its opening; it then owns the input as every overview mode does.
//!   A trackpad gesture opens the declared cube without a press, using this cube only
//!   where built-ins stand in. It drives the turn in faces and names its own snap target.
//! - **Turns** while the button is down: a logical pixel of the pointer across turns it by
//!   `speed_spin_horiz` radians about its vertical axis (to the right: the face shown goes
//!   right), down tilts it by `speed_spin_vert` (within ±45°); the wheel moves it back (down)
//!   or forward (up) by `speed_zoom` a notch.
//! - **Closes** when the button goes up: it turns to the face nearest the front and comes
//!   forward over its opening's time, and asks the policy to show that face's group
//!   (`Request::ActivateGroup`, the cause CUBE); a refusal (or an answer kokeWM drops) turns
//!   it back to the group the output shows. It is gone once it came forward and the policy
//!   answered. Escape turns it back the same way, asking nothing. The switch under the cube
//!   does not slide.
//! - **Draws** each face straight in perspective (`elements::cube`), a bent one strip by strip
//!   (`elements::fold`): no offscreen of its own, so nothing on the GPU to give back or draw
//!   again after a device rebuild, which ends it anyway (J-1187); the sky behind it is
//!   [`super::sky`]'s. Every frame of its output that draws it uses its trial.
//!
//! Wayfire's `deform` bends the faces: ours are flat unless `[effects.cube] deform` names a form
//! ([`prism`]'s bent faces). They bend as the cube opens and are flat again when it has closed.

#[cfg(all(test, feature = "gpu-tests"))]
mod bent_gpu_tests;
pub(super) mod declared;
#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_time;
pub(super) mod prism;
#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::rc::Rc;
use std::time::Duration;

use koke_anim::Curve;
use koke_geom::{GlobalLogical, Homography, Point, Rect, Size};
use koke_time::{Clock as _, MonoTime};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::Id;

use self::prism::{BentFace, MAX_TILT, MAX_ZOOM, OPEN_BACK, Pose, Prism};
use super::Mode;
use super::machine::Phase;
use crate::app::State;
use crate::app::effects::Effect;
use crate::config::{Deform, Easing};
use crate::elements::folded::SceneFold;
use crate::elements::scene::{SceneCover, SceneCube, SceneFace};
use crate::input::{AxisFrame, OutputId};
use crate::wm::groups::GroupId;

/// The left button (linux/input-event-codes.h): with Alt and Ctrl, it opens the cube.
const BTN_LEFT: u32 = 0x110;
/// How long past the end of its opening or closing the input timer moves the cube on, when
/// no frame did.
const LATE: Duration = Duration::from_millis(50);
/// The logical pixels of a wheel's notch, for a scroll that tells none.
pub(super) const NOTCH_PX: f64 = 15.0;

/// One gesture's signed turn per face and the built-in cube's initial zoom.
#[derive(Clone, Copy, Debug)]
pub(super) struct PadCube {
    step: f64,
    zoom: f64,
}

/// The cube while it shows (from its opening to the end of its closing).
#[derive(Debug)]
pub(super) struct Cube {
    output: OutputId,
    /// The groups on its faces, by column: face `i` shows `groups[(shown + i) % n]`.
    groups: Vec<GroupId>,
    /// Where the group the output showed when it opened is in `groups`.
    shown: usize,
    spin: f64,
    tilt: f64,
    zoom: f64,
    opened: MonoTime,
    /// Where the pointer was.
    pointer: Point<f64, GlobalLogical>,
    /// The button that opened it is down: the pointer turns it.
    held: bool,
    closing: Option<Closing>,
    /// How its faces bend, as configured when it opened.
    deform: Deform,
    /// The ids of the faces' black, by face.
    fills: Vec<Id>,
    /// Those of the shades over them while they are bent.
    shades: Vec<Id>,
    background: Id,
    /// The target of its output's latest frame that drew it.
    drawn: Option<MonoTime>,
}

/// A closing cube: it turns from `from` to `to_spin` and comes forward.
#[derive(Copy, Clone, Debug)]
struct Closing {
    from: Pose,
    to_spin: f64,
    start: MonoTime,
    /// The group asked of the policy, until it answers.
    asked: Option<GroupId>,
}

impl Cube {
    /// The groups on its faces, by column.
    pub(super) fn groups(&self) -> &[GroupId] {
        &self.groups
    }

    /// Where it stands at `t`: moving back over its opening, then where the pointer and the
    /// wheel put it; closing, on its way to its face, forward.
    fn pose(&self, t: MonoTime, motion: &Motion) -> Pose {
        match &self.closing {
            Some(closing) => {
                let to = Pose {
                    spin: closing.to_spin,
                    ..Pose::REST
                };
                closing.from.towards(&to, motion.progress(closing.start, t))
            }
            None => {
                let open = motion.progress(self.opened, t);
                Pose {
                    spin: self.spin,
                    tilt: self.tilt,
                    back: open * (OPEN_BACK + self.zoom),
                    bend: open,
                }
            }
        }
    }

    /// When its opening or closing ends.
    fn motion_end(&self, motion: &Motion) -> MonoTime {
        let start = self.closing.as_ref().map_or(self.opened, |c| c.start);
        start.checked_add(motion.duration).unwrap_or(start)
    }

    /// Whether it moves at `t` of its own (opening or closing).
    fn moving(&self, t: MonoTime, motion: &Motion) -> bool {
        t < self.motion_end(motion)
    }
}

/// The cube's opening and closing as configured: their length and curve.
#[derive(Clone, Debug)]
struct Motion {
    duration: Duration,
    curve: Curve,
}

impl Motion {
    /// How far a motion that started at `start` is at `t`, along the curve: 0 to 1.
    fn progress(&self, start: MonoTime, t: MonoTime) -> f64 {
        if self.duration.is_zero() {
            return 1.0;
        }
        let u = t.saturating_duration_since(start).as_secs_f64() / self.duration.as_secs_f64();
        self.curve.value(u.clamp(0.0, 1.0))
    }
}

impl State {
    /// How the cube opens and closes, as configured.
    fn cube_motion(&self) -> Motion {
        let opening = self.config().effects.cube.opening;
        Motion {
            duration: opening.duration,
            curve: match opening.curve {
                Easing::Linear => Curve::wf_linear(),
                Easing::Circle => Curve::wf_circle(),
                Easing::Sigmoid => Curve::wf_sigmoid(),
            },
        }
    }

    /// The first press of `button` (no other button down): with Alt and Ctrl held (neither
    /// Super nor Shift), the left button over an output with groups on its row opens the
    /// cube there, and the press is the cube's (true), whether its trial lets it open or
    /// not; otherwise it is the press's own (false).
    pub(crate) fn begin_cube(&mut self, button: u32) -> bool {
        let mods = self.seat.keyboard.modifier_state();
        if button != BTN_LEFT || !(mods.alt && mods.ctrl) || mods.logo || mods.shift {
            return false;
        }
        self.open_cube(Some(button))
    }

    /// Opens a cube for a gesture, without taking a button from another interaction.
    pub(crate) fn begin_pad_cube(&mut self) -> bool {
        if !self.input.buttons().is_empty() || self.seat.pointer.is_grabbed() {
            return false;
        }
        self.open_cube(None)
    }

    /// Whether [`Self::begin_pad_cube`] would open a cube on `output`, were the pointer free
    /// there.
    pub(crate) fn pad_cube_could_open(&mut self, output: OutputId) -> bool {
        if !self.is_monitor(output) {
            return false;
        }
        let row = self.windows.group_row(output);
        if row.is_none_or(|(groups, _)| groups.len() < 2) {
            return false;
        }
        match self.declared_pad_cube() {
            Some((id, _)) => self.declared_mode_could_open(id, output),
            None => self.built_in_modes_stand_in() && self.effects.may_run(Effect::Cube),
        }
    }

    /// A button owns even a refused press. A gesture owns only a cube that opened.
    fn open_cube(&mut self, button: Option<u32>) -> bool {
        if self.session_locked() || self.mode_owns_pointer() {
            return false;
        }
        let Some(output) = self.pointer_monitor() else {
            return false;
        };
        let Some((groups, shown)) = self.windows.group_row(output) else {
            return false;
        };
        if groups.len() < 2 {
            return false;
        }
        let zoom = self.config().effects.cube.zoom;
        if button.is_none() {
            if let Some((id, paging)) = self.declared_pad_cube() {
                if !self.open_declared_mode(id, output, super::open::Opening::default()) {
                    return false;
                }
                let count = groups.len().min(super::declared::check::MAX_ITEMS);
                let width = paging.period / count as f64;
                self.overview.pad_cube = Some(PadCube {
                    step: if paging.reversed { -width } else { width },
                    zoom,
                });
                return true;
            }
            if !self.built_in_modes_stand_in() {
                return false;
            }
        }
        let now = self.clock.now();
        if !self.admit_heavy(Effect::Cube, now) {
            if let Some(button) = button {
                self.swallow_press(button);
                return true;
            }
            return false;
        }
        let step = -std::f64::consts::TAU / groups.len() as f64;
        self.overview.cube = Some(Cube {
            output,
            deform: self.config().effects.cube.deform,
            fills: groups.iter().map(|_| Id::new()).collect(),
            shades: groups.iter().map(|_| Id::new()).collect(),
            groups,
            shown,
            spin: 0.0,
            tilt: 0.0,
            zoom,
            opened: now,
            pointer: self.pointer_location(),
            held: button.is_some(),
            closing: None,
            background: Id::new(),
            drawn: None,
        });
        self.open_overview(Mode::Cube, output, None);
        if self.overview_shown() != Some((Mode::Cube, output)) {
            self.overview.cube = None;
            return button.is_some();
        }
        if button.is_none() {
            self.overview.pad_cube = Some(PadCube { step, zoom });
        }
        self.redraw_moved();
        true
    }

    /// Absolute displacement from Begin. Positive faces bring the next group forward.
    pub(crate) fn update_pad_cube(&mut self, faces: f64, tilt: f64, zoom: f64) {
        let Some(pad) = self.overview.pad_cube else {
            return;
        };
        let spin = faces * pad.step;
        if !matches!(self.overview_phase(), Phase::Opening | Phase::Active)
            || !spin.is_finite()
            || !tilt.is_finite()
            || !zoom.is_finite()
        {
            return;
        }
        let tilt = tilt.clamp(-MAX_TILT, MAX_TILT);
        if let Some(cube) = &mut self.overview.cube {
            cube.spin = spin;
            cube.tilt = tilt;
            cube.zoom = (pad.zoom + zoom).clamp(-OPEN_BACK, MAX_ZOOM);
        } else {
            self.update_declared_pad_cube(spin, tilt, zoom);
        }
        self.redraw_moved();
    }

    /// Snaps to the signed page counted from Begin, or goes back without a choice.
    pub(crate) fn end_pad_cube(&mut self, target: Option<i32>) {
        let Some(pad) = self.overview.pad_cube else {
            return;
        };
        if !matches!(self.overview_phase(), Phase::Opening | Phase::Active) {
            return;
        }
        let Some(target) = target else {
            self.cancel_overview();
            return;
        };
        let spin = f64::from(target) * pad.step;
        if self.overview.declared.is_some() {
            self.snap_declared_pad_cube(spin);
        } else {
            self.snap_cube(spin);
        }
    }

    /// The pointer went to `at` while a mode owns it: the cube turns with it while its
    /// button is down.
    pub(super) fn cube_pointer_moved(&mut self, at: Point<f64, GlobalLogical>) {
        let look = self.config().effects.cube;
        let Some(cube) = &mut self.overview.cube else {
            return;
        };
        let (dx, dy) = (at.x() - cube.pointer.x(), at.y() - cube.pointer.y());
        cube.pointer = at;
        if !cube.held || cube.closing.is_some() || (dx == 0.0 && dy == 0.0) {
            return;
        }
        cube.spin += dx * look.speed_spin_horiz;
        cube.tilt = (cube.tilt - dy * look.speed_spin_vert).clamp(-MAX_TILT, MAX_TILT);
        self.redraw_moved();
    }

    /// The press on the open mode is taken back: it is no click or drop of what it is on, and
    /// chooses nothing. The cube it opened closes.
    pub(crate) fn overview_press_forgotten(&mut self) {
        self.declared_press_forgotten();
        let Some(cube) = &mut self.overview.cube else {
            return;
        };
        if std::mem::take(&mut cube.held) && cube.closing.is_none() {
            self.cancel_cube();
        }
    }

    /// Every button went up while a mode owns the pointer: the cube turns to the face nearest
    /// the front and asks for its group (see the module documentation).
    pub(crate) fn overview_released(&mut self) {
        if self.overview.pad_cube.is_some() {
            return;
        }
        if self.overview.declared.is_some() {
            self.declared_released();
            return;
        }
        let Some(cube) = &mut self.overview.cube else {
            return;
        };
        if !std::mem::take(&mut cube.held) || cube.closing.is_some() {
            return;
        }
        let spin = cube.spin;
        self.snap_cube(spin);
    }

    fn snap_cube(&mut self, spin: f64) {
        let Some(prism) = self.cube_prism() else {
            self.cancel_cube();
            return;
        };
        let now = self.clock.now();
        let motion = self.cube_motion();
        let Some(cube) = &mut self.overview.cube else {
            return;
        };
        let from = cube.pose(now, &motion);
        let output = cube.output;
        let (face, to_spin) = prism.nearest(spin);
        let group = cube.groups[(cube.shown + face) % cube.groups.len()];
        let asked = (self.windows.shown_group(output) != Some(group)).then_some(group);
        cube.closing = Some(Closing {
            from,
            to_spin,
            start: now,
            asked,
        });
        self.redraw_moved();
        match asked {
            Some(group) => {
                let outs = self
                    .overview
                    .machine
                    .choose(super::Choice::Group { output, group });
                self.overview_did(outs);
            }
            None => self.overview.machine.cancel(),
        }
    }

    /// A scroll `frame` while a mode owns the pointer: the cube moves back or forward
    /// (true); swallowed whatever the mode.
    pub(crate) fn overview_wheel(&mut self, frame: &AxisFrame) -> bool {
        if !self.overview_owns_pointer() {
            return false;
        }
        if self.overview.pad_cube.is_some() || self.pad_expo_held() {
            return true;
        }
        if self.overview.declared.is_some() {
            self.declared_wheel(frame);
            return true;
        }
        let speed = self.config().effects.cube.speed_zoom;
        let Some(cube) = &mut self.overview.cube else {
            return true;
        };
        if cube.closing.is_some() {
            return true;
        }
        let notches = if frame.v120[1] != 0 {
            f64::from(frame.v120[1]) / 120.0
        } else {
            frame.value[1] / NOTCH_PX
        };
        let zoom = (cube.zoom + notches * speed).clamp(-OPEN_BACK, MAX_ZOOM);
        if zoom != cube.zoom && zoom.is_finite() {
            cube.zoom = zoom;
            self.redraw_moved();
        }
        true
    }

    /// Escape or a choice that cannot be made: the cube turns back to the group the output
    /// shows and closes, asking nothing.
    pub(super) fn cancel_cube(&mut self) {
        self.overview.machine.cancel();
        self.cube_back(None);
    }

    /// The cube closes from where it is now towards the face of the group its output shows
    /// (where it was going if the group is none of its faces'), the policy's answer still
    /// awaited for `asked`.
    fn cube_back(&mut self, asked: Option<GroupId>) {
        let prism = self.cube_prism();
        let now = self.clock.now();
        let motion = self.cube_motion();
        let Some(cube) = &self.overview.cube else {
            return;
        };
        let shown = self.windows.shown_group(cube.output);
        let from = cube.pose(now, &motion);
        let face = shown
            .and_then(|group| cube.groups.iter().position(|&g| g == group))
            .map(|at| (at + cube.groups.len() - cube.shown) % cube.groups.len());
        let to_spin = match (face, prism) {
            (Some(face), Some(prism)) => prism.spin_to(face, from.spin),
            _ => cube.closing.map_or(from.spin, |c| c.to_spin),
        };
        if let Some(cube) = &mut self.overview.cube {
            cube.held = false;
            cube.closing = Some(Closing {
                from,
                to_spin,
                start: now,
                asked,
            });
        }
        self.redraw_moved();
    }

    /// The policy answered the switch of `output` to `group` (`allowed`: it switched), or
    /// kokeWM dropped its answer: a cube that asked for it turns back unless it switched,
    /// and closes once it came forward; a window a declared mode's send with `follow` took
    /// from the focus takes it back once it shows (m8-plan 3.3).
    pub(crate) fn overview_group_answered(
        &mut self,
        output: OutputId,
        group: GroupId,
        allowed: bool,
    ) {
        self.declared_follow_answered(output, group, allowed);
        let Some(cube) = &mut self.overview.cube else {
            return;
        };
        let Some(closing) = &mut cube.closing else {
            return;
        };
        if cube.output != output || closing.asked != Some(group) {
            return;
        }
        closing.asked = None;
        if !allowed {
            tracing::debug!(?group, "the policy refused the cube's group");
            self.overview.machine.denied();
            self.cube_back(None);
        }
        let now = self.clock.now();
        self.cube_step(now);
    }

    /// Moves the cube on at `t`: active once its opening ended; gone once it came forward
    /// closing and the policy answered.
    fn cube_step(&mut self, t: MonoTime) {
        let motion = self.cube_motion();
        let Some(cube) = &self.overview.cube else {
            return;
        };
        if cube.moving(t, &motion) {
            return;
        }
        match (self.overview.machine.phase(), &cube.closing) {
            (Phase::Opening, None) => self.overview.machine.opened(),
            (Phase::Closing(_), Some(closing)) if closing.asked.is_none() => {
                let outs = self.overview.machine.closed();
                self.overview_did(outs);
            }
            _ => {}
        }
    }

    /// The prism of the cube on its output, if both are there.
    fn cube_prism(&self) -> Option<Prism> {
        let cube = self.overview.cube.as_ref()?;
        let frame = self.output_frame(cube.output)?;
        let size = Rect::from_size(frame.physical_size()).to_f64().size();
        Prism::new(cube.groups.len(), Size::new(size.w(), size.h()).ok()?)
    }

    /// The cube that output `id` shows in the frame of `target`, the built-in one or a declared
    /// mode's, as the eye sees it.
    pub(in crate::app) fn cube_seen(
        &self,
        id: OutputId,
        target: MonoTime,
    ) -> Option<(Prism, Pose)> {
        if let Some(cube) = self.overview.cube.as_ref().filter(|cube| cube.output == id) {
            return Some((self.cube_prism()?, cube.pose(target, &self.cube_motion())));
        }
        self.open_declared(id)?.cube.as_ref()?.seen()
    }

    /// What the cube draws on output `id` for the frame of `target`, if it shows there: it
    /// first moves on if its opening or closing ended by `target` (a closed cube draws
    /// nothing).
    pub(crate) fn scene_cube(&mut self, id: OutputId, target: MonoTime) -> Option<SceneCube> {
        if self.overview.cube.as_ref()?.output != id {
            return None;
        }
        self.cube_step(target);
        let prism = self.cube_prism()?;
        let motion = self.cube_motion();
        let look = self.config().effects.cube;
        let cube = self.overview.cube.as_ref()?;
        let pose = cube.pose(target, &motion);
        let n = cube.groups.len();
        let face = |index: usize, map, fold, brightness: f64| {
            let group = cube.groups[(cube.shown + index) % n];
            SceneFace {
                part: index,
                map,
                fold,
                brightness: brightness as f32,
                fill: cube.fills[index].clone(),
                windows: self.face_windows(id, Some(group)),
            }
        };
        let faces = match prism.bent(&pose, cube.deform, look.light) {
            Some(bent) => (bent.into_iter())
                .map(|BentFace { index, fold, .. }| {
                    let brightness = fold.brightest();
                    let fold = SceneFold {
                        fold: Rc::new(fold),
                        shade: cube.shades[index].clone(),
                    };
                    face(index, Homography::identity(), Some(fold), brightness)
                })
                .collect(),
            None => (prism.faces(&pose, look.light).iter())
                .map(|flat| face(flat.index, flat.map, None, flat.brightness))
                .collect(),
        };
        let [r, g, b, a] = look.background.premultiplied();
        let background = SceneCover {
            id: cube.background.clone(),
            color: Color32F::new(r, g, b, a),
        };
        if let Some(cube) = &mut self.overview.cube {
            cube.drawn = Some(target);
        }
        // Its frames use its trial (J-1210); it draws in the scene's pass, which no budget
        // watches (ADR-027 decision 12: the acceptance's measurement covers it).
        self.effect_drawn(id, Effect::Cube);
        Some(SceneCube { background, faces })
    }

    /// Whether output `id` needs another frame for the cube: its latest frame drew it
    /// opening or closing.
    pub(crate) fn cube_needs_frame(&self, id: OutputId) -> bool {
        let motion = self.cube_motion();
        self.overview.cube.as_ref().is_some_and(|cube| {
            cube.output == id && cube.drawn.is_some_and(|t| cube.moving(t, &motion))
        })
    }

    /// When the input timer moves the cube on: past the end of its opening or closing, when
    /// no frame did ([`Self::cube_due`]).
    pub(super) fn cube_deadline(&self) -> Option<MonoTime> {
        let cube = self.overview.cube.as_ref()?;
        let motion = self.cube_motion();
        let waits = match (&cube.closing, self.overview.machine.phase()) {
            (None, Phase::Opening) => true,
            (Some(closing), _) => closing.asked.is_none(),
            _ => false,
        };
        waits
            .then(|| cube.motion_end(&motion).checked_add(LATE))
            .flatten()
    }

    /// Moves the cube on at `now` if its opening or closing ended (the input timer).
    pub(super) fn cube_due(&mut self, now: MonoTime) {
        self.cube_step(now);
    }
}
