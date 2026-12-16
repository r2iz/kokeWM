// SPDX-License-Identifier: GPL-3.0-or-later
//! O1's release measurement (not a gate; J-6105: recorded, not chased): one frame's
//! evaluation of an expo-like mode (12 group tiles, a light each, as expo's math), a
//! switcher-like one (24 window miniatures) and a cube-like one (4, 6 and 8 faces, a turn in
//! perspective with its light) against the overview's share of 150 µs (m7-plan 4.11), on the
//! main thread's CPU clock. Run in release, alone, under
//! `scripts/capped.sh --mem 4G --timeout 1800`:
//! `cargo test --release -p kokewm-core --lib -- --ignored --exact
//! app::overview::declared::measure::declared_modes_against_the_share --nocapture`. A short
//! run of the same cases (no thresholds) runs in any build, so that the gates keep it working.

use std::rc::Rc;
use std::time::Duration;

use koke_geom::{Point, Rect, Size};
use koke_time::MonoTime;
use koke_ui::Animation;
use koke_ui::animate::Precision;

use super::check::DeclaredMode;
use super::mode::{Input, ItemId, ModeParts, ProgramParts, Source, Symbol, ValueParts, View};
use super::scene::{ConfigValues, FrameState, Item, Scene};
use super::tests::{parts, template};
use crate::app::ui::ui_clock::{CpuTime as _, ThreadCpu};
use crate::fx::CpuMeter;
use crate::wm::groups::GroupId;

#[derive(Debug)]
struct Meter;

impl CpuMeter for Meter {
    fn taken(&self) -> Duration {
        ThreadCpu.taken()
    }
}

struct NoConfig;

impl ConfigValues for NoConfig {
    fn number(&self, _: &str) -> Option<f64> {
        None
    }
    fn color(&self, _: &str) -> Option<u32> {
        None
    }
    fn animation(&self, _: &str) -> Option<Animation> {
        None
    }
}

/// A KIR1 writer of any op (koke-ir's table), every slot and input f64.
struct Ir {
    inputs: Vec<Input>,
    constants: Vec<f64>,
    code: Vec<[u16; 4]>,
}

impl Ir {
    fn new(inputs: Vec<Input>) -> Self {
        Self {
            inputs,
            constants: Vec::new(),
            code: Vec::new(),
        }
    }

    fn op(&mut self, op: u16, a: u16, b: u16) -> u16 {
        self.code.push([op, a, b, 0]);
        (self.code.len() - 1) as u16
    }

    fn input(&mut self, i: u16) -> u16 {
        self.op(3, i, 0)
    }

    fn c(&mut self, v: f64) -> u16 {
        self.constants.push(v);
        let at = (self.constants.len() - 1) as u16;
        self.op(1, at, 0)
    }

    fn add(&mut self, a: u16, b: u16) -> u16 {
        self.op(10, a, b)
    }

    fn sub(&mut self, a: u16, b: u16) -> u16 {
        self.op(11, a, b)
    }

    fn mul(&mut self, a: u16, b: u16) -> u16 {
        self.op(12, a, b)
    }

    fn div(&mut self, a: u16, b: u16) -> u16 {
        self.op(13, a, b)
    }

    fn sin(&mut self, a: u16) -> u16 {
        self.op(56, a, 0)
    }

    fn cos(&mut self, a: u16) -> u16 {
        self.op(57, a, 0)
    }

    fn abs(&mut self, a: u16) -> u16 {
        self.op(52, a, 0)
    }

    fn min(&mut self, a: u16, b: u16) -> u16 {
        self.op(53, a, b)
    }

    /// The frame program storing `outs` in order.
    fn program(self, outs: &[u16]) -> ProgramParts {
        self.encoded(b"frame", outs)
    }

    /// The driven value's target program storing `outs`.
    fn target(self, outs: &[u16]) -> ProgramParts {
        self.encoded(b"target", outs)
    }

    fn encoded(mut self, entry: &[u8], outs: &[u16]) -> ProgramParts {
        for (slot, &reg) in outs.iter().enumerate() {
            self.code.push([4, slot as u16, reg, 0]);
        }
        let mut out = b"KIR1".to_vec();
        out.extend((outs.len() as u16).to_le_bytes());
        out.extend(std::iter::repeat_n(0u8, outs.len()));
        out.extend((self.inputs.len() as u16).to_le_bytes());
        out.extend((self.constants.len() as u32).to_le_bytes());
        for c in &self.constants {
            out.extend(c.to_bits().to_le_bytes());
        }
        out.extend(1u16.to_le_bytes());
        out.push(u8::try_from(entry.len()).expect("a short name"));
        out.extend(entry);
        out.extend((self.code.len() as u32).to_le_bytes());
        for [op, a, b, c] in &self.code {
            out.extend([*op as u8, 0]);
            for v in [a, b, c] {
                out.extend(v.to_le_bytes());
            }
        }
        ProgramParts {
            code: out,
            inputs: self.inputs,
        }
    }
}

const W: f64 = 2560.0;
const H: f64 = 1440.0;

/// How much of the scenario a run takes.
#[derive(Debug, Clone, Copy)]
struct Plan {
    /// Each case's frames measured.
    frames: u64,
    /// The frames before them (the opening's).
    warm: u64,
}

impl Plan {
    /// The short run that runs in any build.
    const SHORT: Self = Self {
        frames: 12,
        warm: 4,
    };
    /// The release measurement's.
    const MEASURED: Self = Self {
        frames: 4000,
        warm: 400,
    };
}

/// Expo's view of a tile: the zoom between the shown tile filling the output (0) and the
/// grid (1) as `Layout::view`, a tile's map onto the output, and its light.
fn expo() -> ModeParts {
    use Symbol::*;
    let mut ir = Ir::new(vec![
        Input::Symbol(Open),
        Input::Symbol(ItemLeft),
        Input::Symbol(ItemTop),
        Input::Symbol(ItemRight),
        Input::Value(1),
        Input::Symbol(OutputWidth),
        Input::Symbol(OutputHeight),
        Input::Value(0),
    ]);
    let (z, left, top, shrink, light, w, h, focus) = (
        ir.input(0),
        ir.input(1),
        ir.input(2),
        ir.input(3),
        ir.input(4),
        ir.input(5),
        ir.input(6),
        ir.input(7),
    );
    let ws = ir.mul(w, shrink);
    let d = ir.sub(w, ws);
    let dz = ir.mul(d, z);
    let width = ir.add(ws, dz);
    let scale = ir.div(w, width);
    let hs = ir.mul(h, shrink);
    let half = ir.c(0.5);
    let mx0 = ir.mul(w, half);
    let fx = ir.sub(mx0, focus);
    let fz = ir.mul(fx, z);
    let mx = ir.add(focus, fz);
    let my = ir.mul(h, half);
    let wh = ir.mul(width, half);
    let cx = ir.sub(mx, wh);
    let hh0 = ir.mul(hs, half);
    let cy = ir.sub(my, hh0);
    let ox0 = ir.mul(cx, scale);
    let oy0 = ir.mul(cy, scale);
    let s2 = ir.mul(scale, shrink);
    let lx = ir.mul(left, scale);
    let ly = ir.mul(top, scale);
    let ox = ir.sub(lx, ox0);
    let oy = ir.sub(ly, oy0);
    let (zero, one) = (ir.c(0.0), ir.c(1.0));
    let frame = ir.program(&[
        s2, zero, ox, zero, s2, oy, zero, zero, one, light, one, zero,
    ]);
    let mut parts = parts(Source::GroupGrid, vec![template(View::Group, true)], frame);
    // The focus (the chosen tile's middle) and each tile's light: 1 chosen, else 0.7.
    let mut focus = Ir::new(vec![Input::Symbol(Choice), Input::Symbol(OutputWidth)]);
    let (choice, w) = (focus.input(0), focus.input(1));
    let k = focus.c(0.25);
    let a = focus.mul(choice, k);
    let at = focus.mul(a, w);
    let mut light = Ir::new(vec![Input::Symbol(Index), Input::Symbol(Choice)]);
    let (index, choice) = (light.input(0), light.input(1));
    let d = light.sub(index, choice);
    let d = light.abs(d);
    let one = light.c(1.0);
    let d = light.min(d, one);
    let dim = light.c(0.3);
    let off = light.mul(d, dim);
    let lit = light.sub(one, off);
    let timed = Animation::Timed {
        duration_ms: 300,
        curve: Some(koke_anim::Curve::wf_circle()),
    };
    parts.mode_values = vec![ValueParts {
        target: focus.target(&[at]),
        animation: timed.clone(),
        precision: Precision::Px,
    }];
    parts.item_values = vec![ValueParts {
        target: light.target(&[lit]),
        animation: Animation::Timed {
            duration_ms: 200,
            curve: Some(koke_anim::Curve::wf_circle()),
        },
        precision: Precision::Fraction,
    }];
    parts
}

/// Switcher-like: each window's miniature in a row, scaled into its slot.
fn switcher() -> ModeParts {
    use Symbol::*;
    let mut ir = Ir::new(vec![
        Input::Symbol(Index),
        Input::Symbol(ChoiceMotion),
        Input::Symbol(ItemLeft),
        Input::Symbol(ItemRight),
        Input::Symbol(OutputWidth),
        Input::Symbol(Open),
    ]);
    let (index, scroll, left, right, w, open) = (
        ir.input(0),
        ir.input(1),
        ir.input(2),
        ir.input(3),
        ir.input(4),
        ir.input(5),
    );
    let width = ir.sub(right, left);
    let slot = ir.c(300.0);
    let s = ir.div(slot, width);
    let at = ir.sub(index, scroll);
    let x = ir.mul(at, slot);
    let half = ir.c(0.5);
    let mid = ir.mul(w, half);
    let x = ir.add(x, mid);
    let lx = ir.mul(left, s);
    let ox = ir.sub(x, lx);
    let oy = ir.c(400.0);
    let (zero, one) = (ir.c(0.0), ir.c(1.0));
    let frame = ir.program(&[s, zero, ox, zero, s, oy, zero, zero, one, one, open, zero]);
    parts(
        Source::OutputWindows,
        vec![template(View::Window, true)],
        frame,
    )
}

/// Cube-like: face INDEX of COUNT turned by DRAG_X about the vertical axis and tilted by
/// DRAG_Y, seen in perspective (a homography), lit by how square-on it faces, its depth its
/// middle's.
fn cube() -> ModeParts {
    use Symbol::*;
    let mut ir = Ir::new(vec![
        Input::Symbol(Index),
        Input::Symbol(Count),
        Input::Symbol(DragX),
        Input::Symbol(DragY),
        Input::Symbol(Open),
        Input::Symbol(OutputWidth),
        Input::Symbol(OutputHeight),
    ]);
    let (index, count, spin, tilt, open, w, h) = (
        ir.input(0),
        ir.input(1),
        ir.input(2),
        ir.input(3),
        ir.input(4),
        ir.input(5),
        ir.input(6),
    );
    let tau = ir.c(std::f64::consts::TAU);
    let step = ir.div(tau, count);
    let turn = ir.mul(index, step);
    let angle = ir.add(turn, spin);
    let (c, s) = (ir.cos(angle), ir.sin(angle));
    let (ct, st) = (ir.cos(tilt), ir.sin(tilt));
    let half = ir.c(0.5);
    let hw = ir.mul(w, half);
    let hh = ir.mul(h, half);
    let two = ir.c(2.0);
    let eye = ir.mul(w, two);
    let g = ir.div(s, eye);
    let back = ir.mul(open, hh);
    let be = ir.div(back, eye);
    let sw = ir.mul(g, hw);
    let one = ir.c(1.0);
    let i0 = ir.sub(one, sw);
    let i = ir.add(i0, be);
    let wg = ir.mul(hw, g);
    let m00 = ir.add(wg, c);
    let wi = ir.mul(hw, i);
    let cw = ir.mul(c, hw);
    let m02 = ir.sub(wi, cw);
    let hg = ir.mul(hh, g);
    let m10 = ir.mul(hg, ct);
    let hi = ir.mul(hh, i);
    let hs = ir.mul(hh, st);
    let m12a = ir.sub(hi, hh);
    let m12 = ir.add(m12a, hs);
    let zero = ir.c(0.0);
    let lit0 = ir.abs(c);
    let k = ir.c(0.7);
    let lit1 = ir.mul(lit0, k);
    let amb = ir.c(0.3);
    let lit = ir.add(lit1, amb);
    let depth = ir.sub(zero, c);
    let frame = ir.program(&[m00, zero, m02, m10, ct, m12, g, zero, i, lit, one, depth]);
    let mut parts = parts(Source::GroupRow, vec![template(View::Group, true)], frame);
    parts.properties.group_cause = super::mode::GroupCause::Cube;
    parts
}

fn percentile(mut values: Vec<Duration>, p: f64) -> Duration {
    values.sort_unstable();
    values[((values.len() - 1) as f64 * p).round() as usize]
}

fn us(d: Duration) -> f64 {
    d.as_secs_f64() * 1e6
}

/// Each case's frames: the evaluation's CPU time (median, p99, longest), the watch's sum, the
/// nodes drawn and the items the share's cut reused.
fn measure(name: &str, parts: ModeParts, items: Vec<Item>, plan: Plan) {
    let mode = Rc::new(DeclaredMode::check(1, 1, parts).expect("it checks"));
    let total = mode.total_cost;
    let frame_cost = mode.frame.cost;
    let mut scene = Scene::open(mode, &NoConfig);
    let (mut took, mut sums) = (Vec::new(), Vec::new());
    let (mut nodes, mut reused) = (0usize, 0u32);
    let frames = plan.frames;
    for f in 0..frames + plan.warm {
        let t = MonoTime::from_since_origin(
            Duration::from_secs(1000) + Duration::from_micros(f * 6944),
        );
        let state = FrameState {
            open: (f as f64 / 50.0).min(1.0),
            choice: (f / 90 % 12) as f64,
            choice_motion: (f as f64 / 200.0) % 12.0,
            drag_x: f as f64 * 0.013,
            drag_y: 0.2 * (f as f64 * 0.01).sin(),
            wheel: 0.0,
            output_width: W,
            output_height: H,
            output_rect: [0.0, 0.0, W, H],
            rows: 3.0,
            columns: 4.0,
        };
        let before = ThreadCpu.taken();
        let frame = scene.evaluate(t, &state, &items, &Meter);
        let after = ThreadCpu.taken();
        if f >= plan.warm {
            took.push(after.saturating_sub(before));
            sums.push(frame.measured.sum);
            nodes += frame.nodes.len();
            reused += frame.measured.reused;
        }
    }
    let longest = took.iter().max().copied().unwrap_or_default();
    println!(
        "{name}: items {} frame program {frame_cost} units, expanded {total}; evaluate median \
         {:.2} µs p99 {:.2} µs longest {:.2} µs; the watch's sum median {:.2} µs; nodes drawn \
         {:.2} a frame; items reused {reused} (share 150 µs)",
        items.len(),
        us(percentile(took.clone(), 0.5)),
        us(percentile(took, 0.99)),
        us(longest),
        us(percentile(sums, 0.5)),
        nodes as f64 / frames as f64,
    );
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, koke_geom::OutputPhysical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

/// The expo-like, switcher-like and cube-like cases' frames in `plan`, printed.
fn modes(plan: Plan) {
    let shrink = (W - 50.0) / (4.0 * W);
    let tiles: Vec<Item> = (0..12u32)
        .map(|i| {
            let (c, r) = (f64::from(i % 4), f64::from(i / 4));
            Item {
                id: ItemId::Group(GroupId(i + 1)),
                edges: [
                    10.0 + c * (W * shrink + 10.0),
                    50.0 + r * (H * shrink + 10.0),
                    shrink,
                    0.0,
                ],
                content: rect(0.0, 0.0, W, H),
            }
        })
        .collect();
    measure("expo-like, 12 tiles", expo(), tiles, plan);
    let windows: Vec<Item> = (0..24u32)
        .map(|i| Item {
            id: ItemId::Window(koke_policy::contract::PolicyWindowId {
                index: i,
                generation: 0,
            }),
            edges: [
                f64::from(i) * 40.0,
                100.0,
                f64::from(i) * 40.0 + 800.0,
                700.0,
            ],
            content: rect(f64::from(i) * 40.0, 100.0, 800.0, 600.0),
        })
        .collect();
    measure("switcher-like, 24 windows", switcher(), windows, plan);
    for faces in [4u32, 6, 8] {
        let groups = (0..faces)
            .map(|i| Item {
                id: ItemId::Group(GroupId(i + 1)),
                edges: [0.0; 4],
                content: rect(0.0, 0.0, W, H),
            })
            .collect();
        measure(&format!("cube-like, {faces} faces"), cube(), groups, plan);
    }
}

#[test]
#[ignore = "O1's release measurement: run alone, in release (the module's documentation)"]
fn declared_modes_against_the_share() {
    modes(Plan::MEASURED);
}

/// In any build: each mode's frames evaluate (no thresholds; the release run measures).
#[test]
fn declared_modes_in_a_short_run() {
    modes(Plan::SHORT);
}
