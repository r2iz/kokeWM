// SPDX-License-Identifier: GPL-3.0-or-later
//! Declared modes for O2's tests: each template's look (its homography, tint and depth, per
//! item) as constants of a hand-built frame program, evaluated by the scene model on a
//! 640x400 output (or another size).

use std::rc::Rc;
use std::time::Duration;

use koke_geom::{Homography, OutputPhysical, Point, Rect, Size};
use koke_policy::contract::PolicyWindowId;
use koke_time::MonoTime;
use koke_ui::Animation;

use crate::app::overview::Picked;
use crate::app::overview::declared::check::{DeclaredMode, ENTRY};
use crate::app::overview::declared::mode::{
    Closing, Configured, GroupCause, Input, ItemId, ModeParts, ProgramParts, Properties, Source,
    Symbol, Template, View,
};
use crate::app::overview::declared::scene::{ConfigValues, FrameState, Item, Node, Scene};
use crate::app::policy::bridge::policy_window;
use crate::fx::CpuMeter;
use crate::fx::declared::kir::Kir;
use crate::wm::WindowId;
use crate::wm::groups::GroupId;

/// The outputs of a template: a homography (9), a tint (2) and a depth.
const OUTPUTS: usize = 12;

/// How a template's nodes look: per item (one value for all, or one per item index).
#[derive(Clone, Debug)]
pub(crate) struct Look {
    transforms: Vec<Homography<OutputPhysical, OutputPhysical>>,
    brightness: Vec<f64>,
    alphas: Vec<f64>,
    depths: Vec<f64>,
    /// The item indices its per-item values are at (none: 0, 1, …).
    at: Option<Vec<usize>>,
}

impl Look {
    /// One node per item, item `i` mapped by `transforms[i]`; tint 1 and 1, depth 0.
    pub(crate) fn each(transforms: Vec<Homography<OutputPhysical, OutputPhysical>>) -> Self {
        Self {
            transforms,
            brightness: vec![1.0],
            alphas: vec![1.0],
            depths: vec![0.0],
            at: None,
        }
    }

    /// Its per-item values are those of items `indices` (the others' whatever the
    /// polynomial through them gives: items that draw nothing).
    #[cfg(feature = "gpu-tests")]
    pub(crate) fn at(mut self, indices: Vec<usize>) -> Self {
        self.at = Some(indices);
        self
    }

    /// One node mapped by `transform`.
    pub(crate) fn once(transform: Homography<OutputPhysical, OutputPhysical>) -> Self {
        Self::each(vec![transform])
    }

    pub(crate) fn tint(mut self, brightness: f64, alpha: f64) -> Self {
        self.brightness = vec![brightness];
        self.alphas = vec![alpha];
        self
    }

    pub(crate) fn brightness(mut self, brightness: Vec<f64>) -> Self {
        self.brightness = brightness;
        self
    }

    pub(crate) fn alphas(mut self, alphas: Vec<f64>) -> Self {
        self.alphas = alphas;
        self
    }

    pub(crate) fn depth(mut self, depth: f64) -> Self {
        self.depths = vec![depth];
        self
    }

    pub(crate) fn depths(mut self, depths: Vec<f64>) -> Self {
        self.depths = depths;
        self
    }

    /// Its outputs, each as its values per item index, with the indices they are at.
    fn outputs(&self) -> Vec<(Vec<f64>, Vec<usize>)> {
        let entry = |r: usize, c: usize| -> Vec<f64> {
            self.transforms.iter().map(|h| h.rows()[r][c]).collect()
        };
        let mut outputs: Vec<Vec<f64>> = (0..9).map(|i| entry(i / 3, i % 3)).collect();
        outputs.push(self.brightness.clone());
        outputs.push(self.alphas.clone());
        outputs.push(self.depths.clone());
        (outputs.into_iter())
            .map(|values| {
                let at = match &self.at {
                    Some(at) if values.len() == at.len() => at.clone(),
                    _ => (0..values.len()).collect(),
                };
                (values, at)
            })
            .collect()
    }
}

/// The template of `view` whose outputs are the `place`th look's.
pub(crate) fn template(view: View, for_each: bool, place: usize) -> Template {
    Template {
        view,
        for_each,
        transform: OUTPUTS * place,
        tint: Some(OUTPUTS * place + 9),
        depth: Some(OUTPUTS * place + 11),
        panels: false,
    }
}

/// `values[k]` at INDEX = `at[k]` (Lagrange's polynomial through them; values all the same: a
/// constant).
fn per_index(kir: &mut Kir, index: u16, values: &[f64], at: &[usize]) -> u16 {
    if let [first, rest @ ..] = values
        && rest.iter().all(|v| v.to_bits() == first.to_bits())
    {
        return kir.constant(*first);
    }
    let n = values.len();
    let x = |k: usize| at[k] as f64;
    let mut sum = kir.constant(0.0);
    for (k, &v) in values.iter().enumerate() {
        let denominator: f64 = (0..n).filter(|&j| j != k).map(|j| x(k) - x(j)).product();
        let mut term = kir.constant(v / denominator);
        for j in (0..n).filter(|&j| j != k) {
            let at = kir.constant(x(j));
            let factor = kir.sub(index, at);
            term = kir.mul(term, factor);
        }
        sum = kir.add(sum, term);
    }
    sum
}

/// The frame program of `looks` (reading INDEX).
fn frame_program(looks: &[Look]) -> ProgramParts {
    let outputs: Vec<(Vec<f64>, Vec<usize>)> = looks.iter().flat_map(Look::outputs).collect();
    let mut kir = Kir::new(u16::try_from(outputs.len()).expect("few outputs"), 1);
    let index = kir.input(0);
    let regs: Vec<u16> = (outputs.iter())
        .map(|(values, at)| per_index(&mut kir, index, values, at))
        .collect();
    for (slot, reg) in regs.into_iter().enumerate() {
        kir.store(u16::try_from(slot).expect("a slot"), reg);
    }
    ProgramParts {
        code: kir.bytes(ENTRY),
        inputs: vec![Input::Symbol(Symbol::Index)],
    }
}

/// A mode over `source` of `templates` whose looks are `looks`, on Wayfire's `#1A1A1AFF`,
/// checked.
pub(crate) fn mode(source: Source, templates: Vec<Template>, looks: &[Look]) -> Rc<DeclaredMode> {
    mode_on(source, templates, looks, 0x1a1a1aff)
}

/// As [`mode`], on `background` (RGBA8).
pub(crate) fn mode_on(
    source: Source,
    templates: Vec<Template>,
    looks: &[Look],
    background: u32,
) -> Rc<DeclaredMode> {
    let parts = ModeParts {
        properties: Properties {
            source,
            closing: Closing::AtOnce,
            holds_modifiers: false,
            shows_group_switch: false,
            group_cause: GroupCause::Expo,
            window_source: Picked::Overview,
        },
        background: Configured::constant(background),
        templates,
        frame: frame_program(looks),
        inputs: Vec::new(),
        drag: None,
        wheel: None,
        open_animation: Configured::constant(Animation::None),
        mode_values: Vec::new(),
        item_values: Vec::new(),
        pointer_chooses: false,
    };
    Rc::new(DeclaredMode::check(1, 1, parts).expect("the mode checks"))
}

/// No configuration.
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

/// A meter that never moves (no cut).
#[derive(Debug)]
struct Still;

impl CpuMeter for Still {
    fn taken(&self) -> Duration {
        Duration::ZERO
    }
}

/// The nodes (far to near) of one frame of a mode over `source` on a 640x400 output.
pub(crate) fn evaluate(
    source: Source,
    templates: Vec<Template>,
    looks: &[Look],
    items: &[Item],
) -> Vec<Node> {
    evaluate_on((640.0, 400.0), source, templates, looks, items)
}

/// As [`evaluate`], on an output of physical size `(w, h)` at scale 1.
pub(crate) fn evaluate_on(
    (w, h): (f64, f64),
    source: Source,
    templates: Vec<Template>,
    looks: &[Look],
    items: &[Item],
) -> Vec<Node> {
    let mode = mode(source, templates, looks);
    let state = FrameState {
        open: 1.0,
        output_width: w,
        output_height: h,
        output_rect: [0.0, 0.0, w, h],
        rows: 1.0,
        columns: items.len() as f64,
        ..FrameState::default()
    };
    let mut scene = Scene::open(mode, &NoConfig);
    scene
        .evaluate(MonoTime::ORIGIN, &state, items, &Still)
        .nodes
        .clone()
}

pub(crate) fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, OutputPhysical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

/// The homography of `rows`.
pub(crate) fn homography_of(rows: [[f64; 3]; 3]) -> Homography<OutputPhysical, OutputPhysical> {
    Homography::from_rows(rows)
}

/// The homography of the unit square onto `r`.
pub(crate) fn unit_onto(
    r: Rect<f64, OutputPhysical>,
) -> Homography<OutputPhysical, OutputPhysical> {
    homography_of([
        [r.width(), 0.0, r.left()],
        [0.0, r.height(), r.top()],
        [0.0, 0.0, 1.0],
    ])
}

/// Group items `ns` of a 640x400 output.
pub(crate) fn groups(ns: &[u32]) -> Vec<Item> {
    ns.iter()
        .map(|&n| group(n, rect(0.0, 0.0, 640.0, 400.0)))
        .collect()
}

/// Group item `n` on an output of `content`.
pub(crate) fn group(n: u32, content: Rect<f64, OutputPhysical>) -> Item {
    Item {
        id: ItemId::Group(GroupId(n)),
        edges: [0.0, 0.0, content.width(), content.height()],
        content,
    }
}

/// Window item `n` (generation 0) whose content is `content`.
pub(crate) fn window(n: u32, content: Rect<f64, OutputPhysical>) -> Item {
    Item {
        id: ItemId::Window(policy_id(n)),
        edges: [
            content.left(),
            content.top(),
            content.right(),
            content.bottom(),
        ],
        content,
    }
}

/// The window item of kokeWM's window `id`, whose content is `content`.
pub(crate) fn window_of(id: WindowId, content: Rect<f64, OutputPhysical>) -> Item {
    Item {
        id: ItemId::Window(policy_window(id)),
        ..window(0, content)
    }
}

/// The policy's id of window `index` (generation 0).
pub(crate) fn policy_id(index: u32) -> PolicyWindowId {
    PolicyWindowId {
        index,
        generation: 0,
    }
}
