// SPDX-License-Identifier: GPL-3.0-or-later
//! O1's L0 of the declared modes, with hand-built KIR1 programs (never the wire fixture:
//! JOIN joins the two).

mod check;
mod choice;
mod facts;
mod rules;
mod scene;
mod seam;
mod sound;
mod values;
mod watch;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use koke_geom::{OutputPhysical, Point, Rect, Size};
use koke_time::MonoTime;
use koke_ui::Animation;

use super::check::DeclaredMode;
use super::mode::{
    Closing, Configured, GroupCause, Input, ItemId, ModeParts, ProgramParts, Properties, Source,
    Symbol, Template, View,
};
use super::scene::{ConfigValues, FrameState, Item};
use crate::app::overview::Picked;
use crate::fx::CpuMeter;
use crate::fx::declared::kir::Kir;
use crate::wm::groups::GroupId;

/// One output of a hand-built frame program.
#[derive(Copy, Clone, Debug)]
pub(super) enum Out {
    Const(f64),
    /// The program's input of this place.
    In(u16),
}

/// A frame program reading `inputs`, storing `outs` in order.
pub(super) fn program(inputs: Vec<Input>, outs: &[Out]) -> ProgramParts {
    program_at(super::check::ENTRY, inputs, outs)
}

/// As [`program`], a driven value's target program.
pub(super) fn target_program(inputs: Vec<Input>, outs: &[Out]) -> ProgramParts {
    program_at(super::check::TARGET_ENTRY, inputs, outs)
}

fn program_at(entry: &str, inputs: Vec<Input>, outs: &[Out]) -> ProgramParts {
    let mut kir = Kir::new(
        u16::try_from(outs.len()).expect("few outputs"),
        u16::try_from(inputs.len()).expect("few inputs"),
    );
    let regs: Vec<u16> = outs
        .iter()
        .map(|out| match *out {
            Out::Const(v) => kir.constant(v),
            Out::In(i) => kir.input(i),
        })
        .collect();
    for (slot, reg) in regs.into_iter().enumerate() {
        kir.store(u16::try_from(slot).expect("a slot"), reg);
    }
    ProgramParts {
        code: kir.bytes(entry),
        inputs,
    }
}

/// A frame program of `outputs` outputs (all the same constant) that costs exactly `cost`
/// units: a constant, adds, a store each (every op of them weighs 1).
pub(super) fn costing(cost: u32, outputs: u16) -> ProgramParts {
    costing_at(super::check::ENTRY, cost, outputs)
}

/// As [`costing`], a driven value's target program.
pub(super) fn target_costing(cost: u32, outputs: u16) -> ProgramParts {
    costing_at(super::check::TARGET_ENTRY, cost, outputs)
}

fn costing_at(entry: &str, cost: u32, outputs: u16) -> ProgramParts {
    assert!(cost > u32::from(outputs), "{cost} pays for the stores");
    let mut kir = Kir::new(outputs, 0);
    let mut reg = kir.constant(0.0);
    for _ in 0..(cost - 1 - u32::from(outputs)) {
        reg = kir.add(reg, reg);
    }
    for slot in 0..outputs {
        kir.store(slot, reg);
    }
    ProgramParts {
        code: kir.bytes(entry),
        inputs: Vec::new(),
    }
}

/// The 12 outputs of the [`template`]: a homography, a tint and a depth.
pub(super) const OUTPUTS: usize = 12;

/// A template of `view` whose transform is outputs 0–8, tint 9–10 and depth 11.
pub(super) fn template(view: View, for_each: bool) -> Template {
    Template {
        view,
        for_each,
        transform: 0,
        tint: Some(9),
        depth: Some(11),
        panels: false,
    }
}

/// The free node: the item's edges drive its unit square's x scale (left), its x move (top),
/// its w (right) and its depth (bottom); tint 1, 1.
pub(super) fn free_node() -> ProgramParts {
    use Out::{Const, In};
    program(
        vec![
            Input::Symbol(Symbol::ItemLeft),
            Input::Symbol(Symbol::ItemTop),
            Input::Symbol(Symbol::ItemRight),
            Input::Symbol(Symbol::ItemBottom),
        ],
        &[
            In(0),
            Const(0.0),
            In(1),
            Const(0.0),
            Const(1.0),
            Const(0.0),
            Const(0.0),
            Const(0.0),
            In(2),
            Const(1.0),
            Const(1.0),
            In(3),
        ],
    )
}

pub(super) fn properties(source: Source) -> Properties {
    Properties {
        source,
        closing: Closing::AtOnce,
        holds_modifiers: false,
        shows_group_switch: false,
        group_cause: GroupCause::Expo,
        window_source: Picked::Overview,
    }
}

/// A mode over `source` of `templates` and `frame`, and nothing else.
pub(super) fn parts(source: Source, templates: Vec<Template>, frame: ProgramParts) -> ModeParts {
    ModeParts {
        properties: properties(source),
        background: Configured::constant(0x1a1a1aff),
        templates,
        frame,
        inputs: Vec::new(),
        drag: None,
        wheel: None,
        open_animation: Configured::constant(Animation::None),
        mode_values: Vec::new(),
        item_values: Vec::new(),
        pointer_chooses: false,
    }
}

pub(super) fn checked(parts: ModeParts) -> Rc<DeclaredMode> {
    Rc::new(DeclaredMode::check(1, 1, parts).expect("the mode checks"))
}

/// A configuration of numbers, colors and animations by path.
#[derive(Default)]
pub(super) struct Config {
    pub(super) numbers: BTreeMap<String, f64>,
    pub(super) colors: BTreeMap<String, u32>,
    pub(super) animations: BTreeMap<String, Animation>,
}

impl ConfigValues for Config {
    fn number(&self, path: &str) -> Option<f64> {
        self.numbers.get(path).copied()
    }
    fn color(&self, path: &str) -> Option<u32> {
        self.colors.get(path).copied()
    }
    fn animation(&self, path: &str) -> Option<Animation> {
        self.animations.get(path).cloned()
    }
}

/// A CPU meter whose every reading is `step` past the one before.
#[derive(Debug)]
pub(super) struct Ticking {
    now: Cell<Duration>,
    pub(super) step: Cell<Duration>,
}

impl Ticking {
    pub(super) fn new(us: u64) -> Self {
        Self {
            now: Cell::new(Duration::ZERO),
            step: Cell::new(Duration::from_micros(us)),
        }
    }
}

impl CpuMeter for Ticking {
    fn taken(&self) -> Duration {
        let now = self.now.get() + self.step.get();
        self.now.set(now);
        now
    }
}

pub(super) fn at(ms: u64) -> MonoTime {
    MonoTime::ORIGIN
        .checked_add(Duration::from_millis(ms))
        .expect("a time")
}

pub(super) fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, OutputPhysical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

/// Window item `n` with `edges`, its content `content`.
pub(super) fn window(n: u32, edges: [f64; 4], content: Rect<f64, OutputPhysical>) -> Item {
    Item {
        id: ItemId::Window(koke_policy::contract::PolicyWindowId {
            index: n,
            generation: 0,
        }),
        edges,
        content,
    }
}

/// Group item `n` with `edges`, its content the 1000x500 output.
pub(super) fn group(n: u32, edges: [f64; 4]) -> Item {
    Item {
        id: ItemId::Group(GroupId(n)),
        edges,
        content: rect(0.0, 0.0, 1000.0, 500.0),
    }
}

/// A 1000x500 output, open.
pub(super) fn state() -> FrameState {
    FrameState {
        open: 1.0,
        output_width: 1000.0,
        output_height: 500.0,
        ..FrameState::default()
    }
}

pub(super) fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}
