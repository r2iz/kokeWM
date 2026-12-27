// SPDX-License-Identifier: GPL-3.0-or-later
//! One open mode's scene, evaluated frame by frame (m7-plan 4.6; J-3455, CX2-7, CX2-11): the
//! templates over the source's items to nodes drawn far to near, and hit near to far from the
//! same frame.
//!
//! | Step | |
//! |---|---|
//! | open | [`Scene::open`] resolves the config paths the mode names (the programs' config inputs, the background, the motions, the drag's scales, the wheel's step) once |
//! | the run of no item | first, every frame: the mode values' targets (driven: [`super::values`]) and, if a template is not `for_each`, the frame program once (INDEX 0, the item's edges the output's logical rectangle, the item's values 0: the SDK's reading, J-6676) |
//! | the items | then each item (at most 64), in the source's order from the one the frame before's cut stopped at (round to the first): its values' targets, its values, the frame program, each reading as INDEX the one the source gives it (a group grid's cell number, holes counted: J-6687; its place otherwise); each `for_each` template takes its outputs |
//! | COUNT | the count of the items evaluated: the source's items, which the app already bounds to 64 (`modes::world`), so paging, cycling and the frame read one count (CX11-3, CX10-2) |
//! | share | once the frame's evaluations took more than the overview's share (150 µs, m7-plan 4.11), each item left takes its outputs of the last frame that evaluated it (by its stable ID); one with none is evaluated all the same (nothing to reuse), and the next frame starts at the first item left as it was, so the cut goes round the items and none is left out or kept as it was |
//! | a node | its homography (nine outputs, row by row) maps its unit square onto the output (the SDK's reading: the view's own coordinates 0..1; J-6706); kokeWM puts its clip rectangle (GROUP and a WINDOWS_IN_PLACE of no item: the output's; WINDOW and in place for each item: the item's) on that square, so its map takes the clip onto the output; it is neither drawn nor hit when an output it reads is not finite, a corner does not project (`w ≤ ε`: koke-geom's `NearPlane`), the image has no area, or it shows its back (`faces_front`); a WINDOW of no item shows nothing. The first two are the mode's faults, which the frame keeps ([`Frame::faults`]: the copy's default tier's condition, `super::sound`) |
//! | between frames | [`Scene::retarget`]: an input's change drives the mode's and the items' values that have a state to their targets at its time (J-6964; a Fresh one waits for the first frame that finds it: `super::values`); it draws, hits and times nothing, and is bounded by the declaration's expanded total (65,536 units), not by the share |
//! | order | far to near by depth (larger is farther), ties in declaration order (template, then item): a painter's algorithm, no depth buffer |
//! | hits | the last evaluated frame's nodes near to far, each by its inverse map (`drawn_at`) into its clip rectangle |
//!
//! The space of the maps is the output's physical one: the app gives the output's size and the
//! items' content rectangles in it.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use koke_geom::{Homography, OutputPhysical, Point, ProjectionError, Rect, Size};
use koke_ir::Solver;
use koke_time::MonoTime;
use koke_ui::Animation;

use super::check::{Checked, DeclaredMode, MAX_ITEMS};
use super::mode::Input;
use super::mode::{ItemId, Symbol, Template, View};
use super::values::DrivenValues;
use crate::elements::fold::Fold;
use crate::fx::CpuMeter;
use crate::fx::cpu_watch::WatchKind;

/// The config.toml values a mode may name by path (the app's, from its configuration).
pub(crate) trait ConfigValues {
    /// The number (a bool: 1 or 0) at `path`.
    fn number(&self, path: &str) -> Option<f64>;
    /// The RGBA8 color at `path`.
    fn color(&self, path: &str) -> Option<u32>;
    /// The animation at `path`.
    fn animation(&self, path: &str) -> Option<Animation>;
}

/// The values a frame's programs read that are the mode's, not an item's: the app's state of
/// the open mode and of its output.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct FrameState {
    pub(crate) open: f64,
    pub(crate) choice: f64,
    pub(crate) choice_motion: f64,
    pub(crate) drag_x: f64,
    pub(crate) drag_y: f64,
    pub(crate) wheel: f64,
    /// The output's physical size.
    pub(crate) output_width: f64,
    pub(crate) output_height: f64,
    /// The output's logical rectangle's edges: left, top, right, bottom (what the run of no
    /// item and the mode values' targets read as the ITEM_* symbols: J-6676).
    pub(crate) output_rect: [f64; 4],
    pub(crate) rows: f64,
    pub(crate) columns: f64,
}

/// One item of the source, in its order.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Item {
    pub(crate) id: ItemId,
    /// Its logical rectangle's edges: left, top, right, bottom (the ITEM_* symbols).
    pub(crate) edges: [f64; 4],
    /// What a WINDOW or in-place node of it shows, on the output's physical space.
    pub(crate) content: Rect<f64, OutputPhysical>,
}

/// A node's brightness and alpha, each in [0, 1].
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Tint {
    pub(crate) brightness: f64,
    pub(crate) alpha: f64,
}

/// One node of an evaluated frame.
#[derive(Clone, Debug)]
pub(crate) struct Node {
    /// Its template's place.
    pub(crate) template: usize,
    /// Its item's place in the source and ID (`for_each`), or none.
    pub(crate) item: Option<(usize, ItemId)>,
    pub(crate) view: View,
    pub(crate) panels: bool,
    /// Its frame program's homography: its unit square onto the output (the tests read it;
    /// the map is what is drawn).
    #[cfg(test)]
    pub(crate) transform: Homography<OutputPhysical, OutputPhysical>,
    /// The map of its clip rectangle onto the output (the clip onto the unit square, then
    /// [`Self::transform`]).
    pub(crate) map: Homography<OutputPhysical, OutputPhysical>,
    /// What it shows, before the map.
    pub(crate) clip: Rect<f64, OutputPhysical>,
    /// The clip rectangle's corners on the output (the tests read them).
    #[cfg(test)]
    pub(crate) quad: koke_geom::ProjectedQuad<OutputPhysical>,
    pub(crate) depth: f64,
    pub(crate) tint: Tint,
    /// A bent face of the cube, in place of the map.
    pub(crate) fold: Option<Rc<Fold>>,
    back: Homography<OutputPhysical, OutputPhysical>,
}

impl Node {
    /// The node on the bent face `fold`, `dimmed` below its light.
    pub(crate) fn bent(self, fold: Fold, dimmed: f64) -> Self {
        Self {
            tint: Tint {
                brightness: (fold.brightest() * dimmed).clamp(0.0, 1.0),
                ..self.tint
            },
            fold: Some(Rc::new(fold)),
            ..self
        }
    }

    /// The point of its clip rectangle drawn at output point `p`, if it draws one there.
    pub(crate) fn drawn_at(
        &self,
        p: Point<f64, OutputPhysical>,
    ) -> Option<Point<f64, OutputPhysical>> {
        if let Some(fold) = &self.fold {
            return fold.at(p).filter(|&at| self.clip.contains_point(at));
        }
        // A point drawn from the clip maps back at w = 1 / (its w forward): above 0, but
        // below the near plane's line when the outputs' scale is large, so that line (which
        // `Homography::map` applies) is not this map's.
        let [x, y, w] = self.back.homogeneous(p);
        if w.is_nan() || w <= 0.0 {
            return None;
        }
        let at = Point::new(x / w, y / w);
        (at.x().is_finite() && at.y().is_finite() && self.clip.contains_point(at)).then_some(at)
    }
}

/// A node under a point.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Hit {
    pub(crate) template: usize,
    pub(crate) item: Option<(usize, ItemId)>,
    pub(crate) view: View,
    /// The point of its clip rectangle there.
    pub(crate) at: Point<f64, OutputPhysical>,
}

/// What a frame's evaluation took of the main thread (m7-plan 4.11; the CPU watch's units:
/// the run of no item, and each item evaluated).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Measured {
    pub(crate) sum: Duration,
    pub(crate) longest: Duration,
    pub(crate) evaluations: u32,
    /// The items that took their outputs of the frame before (over the share).
    pub(crate) reused: u32,
}

/// One evaluated frame: its nodes far to near.
#[derive(Clone, Debug, Default)]
pub(crate) struct Frame {
    pub(crate) nodes: Vec<Node>,
    pub(crate) measured: Measured,
    /// The nodes neither drawn nor hit for a fault of the mode's (an output that is not
    /// finite, a corner on the near plane), not for one that shows its back or no area: what
    /// the copy's default tier's condition looks for (`super::sound`).
    pub(crate) faults: Vec<Fault>,
}

/// A node a frame does not draw for a fault of the mode's.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fault {
    pub(crate) template: usize,
    /// Its item's place in the source, or none (the run of no item).
    pub(crate) item: Option<usize>,
    pub(crate) why: Why,
}

/// Why a node is faulty.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// An output it reads is not finite.
    NotFinite,
    /// A corner of its clip lies on or behind the near plane (`w ≤ ε`).
    NearPlane,
}

/// What a template makes of one run's outputs.
#[expect(
    clippy::large_enum_variant,
    reason = "one node at a time on the stack, as the `Option<Node>` before; boxing would allocate each node of each frame"
)]
enum Built {
    Drawn(Node),
    /// Not drawn, and no fault: it shows its back, has no area, or is a WINDOW of no item.
    Hidden,
    Faulty(Fault),
}

impl Measured {
    /// One more unit, which took `took`.
    fn unit(&mut self, took: Duration) {
        self.sum += took;
        self.longest = self.longest.max(took);
        self.evaluations += 1;
    }
}

impl Frame {
    /// The nearest node at output point `p` that `hits` takes (near to far).
    pub(crate) fn hit_where(
        &self,
        p: Point<f64, OutputPhysical>,
        hits: impl Fn(&Node) -> bool,
    ) -> Option<Hit> {
        self.nodes
            .iter()
            .rev()
            .filter(|n| hits(n))
            .find_map(|node| {
                node.drawn_at(p).map(|at| Hit {
                    template: node.template,
                    item: node.item,
                    view: node.view,
                    at,
                })
            })
    }

    /// The nearest node at output point `p`.
    pub(crate) fn hit(&self, p: Point<f64, OutputPhysical>) -> Option<Hit> {
        self.hit_where(p, |_| true)
    }
}

/// The mode's settings as the configuration had them when it opened.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Settings {
    /// RGBA8.
    pub(crate) background: u32,
    pub(crate) open_animation: Animation,
    pub(crate) scale_x: f64,
    pub(crate) scale_y: f64,
    pub(crate) snap_animation: Animation,
    pub(crate) wheel_step: f64,
}

impl Settings {
    /// `mode`'s settings, each config path over its constant where `config` has it.
    pub(crate) fn resolve(mode: &DeclaredMode, config: &dyn ConfigValues) -> Self {
        let number = |c: &super::mode::Configured<f64>| {
            c.from_config
                .as_deref()
                .and_then(|p| config.number(p))
                .unwrap_or(c.value)
        };
        let animation = |c: &super::mode::Configured<Animation>| {
            c.from_config
                .as_deref()
                .and_then(|p| config.animation(p))
                .unwrap_or_else(|| c.value.clone())
        };
        let drag = mode.drag.as_ref();
        Self {
            background: (mode.background.from_config.as_deref())
                .and_then(|p| config.color(p))
                .unwrap_or(mode.background.value),
            open_animation: animation(&mode.open_animation),
            scale_x: drag.map_or(0.0, |d| number(&d.scale_x)),
            scale_y: drag.map_or(0.0, |d| number(&d.scale_y)),
            snap_animation: drag.map_or(Animation::None, |d| animation(&d.snap_animation)),
            wheel_step: mode.wheel.as_ref().map_or(0.0, |w| number(&w.step)),
        }
    }
}

/// A program and its config inputs' values, resolved at the open.
#[derive(Debug)]
struct Bound {
    configs: Vec<f64>,
}

impl Bound {
    fn of(checked: &Checked, config: &dyn ConfigValues) -> Self {
        let configs = (checked.inputs.iter())
            .map(|input| match input {
                Input::Config(path) => config.number(path).unwrap_or(f64::NAN),
                _ => f64::NAN,
            })
            .collect();
        Self { configs }
    }
}

/// The item a run is for, if any.
#[derive(Copy, Clone)]
struct Run<'a> {
    item: Option<(usize, &'a Item)>,
    /// The INDEX the run reads (the source's for its item; 0 in the run of no item).
    index: f64,
    /// The driven values the frame program reads: the mode's, then the item's.
    values: &'a [f64],
}

/// An open mode's scene: what it evaluates each frame from, and its last frame.
#[derive(Debug)]
pub(crate) struct Scene {
    mode: Rc<DeclaredMode>,
    settings: Settings,
    frame_program: Bound,
    mode_targets: Vec<Bound>,
    item_targets: Vec<Bound>,
    values: DrivenValues,
    /// Each item's frame outputs of the last frame that evaluated it.
    last: BTreeMap<ItemId, Vec<f64>>,
    /// The first item the last frame's cut left as it was: the next frame's items start
    /// there.
    resume: Option<ItemId>,
    solver: Solver,
    frame: Frame,
}

impl Scene {
    /// `mode` as it opens, its config paths read from `config`.
    pub(crate) fn open(mode: Rc<DeclaredMode>, config: &dyn ConfigValues) -> Self {
        Self {
            settings: Settings::resolve(&mode, config),
            frame_program: Bound::of(&mode.frame, config),
            mode_targets: (mode.mode_values.iter())
                .map(|v| Bound::of(&v.target, config))
                .collect(),
            item_targets: (mode.item_values.iter())
                .map(|v| Bound::of(&v.target, config))
                .collect(),
            values: DrivenValues::new(mode.mode_values.len()),
            last: BTreeMap::new(),
            resume: None,
            solver: Solver::default(),
            frame: Frame::default(),
            mode,
        }
    }

    /// Its mode.
    pub(crate) fn mode(&self) -> &Rc<DeclaredMode> {
        &self.mode
    }

    /// Its settings.
    pub(crate) fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Its last evaluated frame.
    #[cfg(test)]
    pub(crate) fn last_frame(&self) -> &Frame {
        &self.frame
    }

    /// Mode value `i`'s value at `t`.
    #[cfg(test)]
    pub(crate) fn mode_value(&self, i: usize, t: MonoTime) -> f64 {
        self.values.mode[i].value(t)
    }

    /// Whether its driven values rest at simulation time `sim_now`.
    pub(crate) fn values_rest(&self, sim_now: MonoTime) -> bool {
        self.values.is_done(sim_now)
    }

    /// [`Self::evaluate_indexed`] with each item's INDEX its place among the items.
    #[cfg(test)]
    pub(crate) fn evaluate(
        &mut self,
        t: MonoTime,
        state: &FrameState,
        items: &[Item],
        cpu: &dyn CpuMeter,
    ) -> &Frame {
        let indices: Vec<f64> = (0..items.len()).map(|i| i as f64).collect();
        self.evaluate_indexed(t, state, items, &indices, cpu)
    }

    /// Drives its values to their targets as `state` and `items` have them at `t`, between
    /// frames (an input's time: a target the input changed starts moving then, as today's
    /// modes start at the input, not at the next frame's target time; J-6964); a value with
    /// no state yet waits for its first frame. Nothing is drawn, hit or timed; the next frame
    /// finds the same targets and goes on.
    pub(crate) fn retarget(
        &mut self,
        t: MonoTime,
        state: &FrameState,
        items: &[Item],
        indices: &[f64],
    ) {
        let items = &items[..items.len().min(MAX_ITEMS)];
        let mode = Rc::clone(&self.mode);
        for (i, value) in mode.mode_values.iter().enumerate() {
            let bound = (&value.target, &self.mode_targets[i]);
            let target = run_target(&mut self.solver, bound, state, None, 0.0, items.len());
            self.values.mode[i].retarget(target, &value.animation, value.precision, t);
        }
        for (index, item) in items.iter().enumerate() {
            let at = indices.get(index).copied().unwrap_or(index as f64);
            for (i, value) in mode.item_values.iter().enumerate() {
                let bound = (&value.target, &self.item_targets[i]);
                let run = Some((index, item));
                let target = run_target(&mut self.solver, bound, state, run, at, items.len());
                let driven = &mut self.values.item(item.id, mode.item_values.len())[i];
                driven.retarget(target, &value.animation, value.precision, t);
            }
        }
    }

    /// Evaluates the frame for `t` (the module's table) of the source's `items` with the
    /// mode's `state`, each item reading as INDEX the one `indices` gives it (the source's:
    /// a group grid's cell number, J-6687; its place otherwise), timing each unit on `cpu`;
    /// the frame is then the one drawn and hit.
    pub(crate) fn evaluate_indexed(
        &mut self,
        t: MonoTime,
        state: &FrameState,
        items: &[Item],
        indices: &[f64],
        cpu: &dyn CpuMeter,
    ) -> &Frame {
        let items = &items[..items.len().min(MAX_ITEMS)];
        let index_of = |i: usize| indices.get(i).copied().unwrap_or(i as f64);
        let ids: Vec<ItemId> = items.iter().map(|i| i.id).collect();
        self.values.keep(&ids);
        self.last.retain(|id, _| ids.contains(id));
        let mode = Rc::clone(&self.mode);
        let share = WatchKind::Overview.share();
        let mut measured = Measured::default();

        let before = cpu.taken();
        let mut values: Vec<f64> =
            Vec::with_capacity(mode.mode_values.len() + mode.item_values.len());
        for (i, value) in mode.mode_values.iter().enumerate() {
            let target = run_target(
                &mut self.solver,
                (&value.target, &self.mode_targets[i]),
                state,
                None,
                0.0,
                items.len(),
            );
            values.push(self.values.mode[i].drive(target, &value.animation, value.precision, t));
        }
        values.resize(values.len() + mode.item_values.len(), 0.0);
        let once = mode.templates.iter().any(|t| !t.for_each).then(|| {
            self.frame_outputs(
                state,
                Run {
                    item: None,
                    index: 0.0,
                    values: &values,
                },
                items.len(),
            )
        });
        measured.unit(cpu.taken().saturating_sub(before));

        let mut outputs: Vec<Option<Vec<f64>>> = vec![None; items.len()];
        if mode.templates.iter().any(|t| t.for_each) {
            let first = mode.mode_values.len();
            let start = (self.resume)
                .and_then(|id| items.iter().position(|item| item.id == id))
                .unwrap_or(0);
            let mut resume = None;
            for index in (start..items.len()).chain(0..start) {
                let item = &items[index];
                if measured.sum > share
                    && let Some(previous) = self.last.get(&item.id)
                {
                    resume.get_or_insert(item.id);
                    measured.reused += 1;
                    outputs[index] = Some(previous.clone());
                    continue;
                }
                let before = cpu.taken();
                for (i, value) in mode.item_values.iter().enumerate() {
                    let target = run_target(
                        &mut self.solver,
                        (&value.target, &self.item_targets[i]),
                        state,
                        Some((index, item)),
                        index_of(index),
                        items.len(),
                    );
                    let driven = &mut self.values.item(item.id, mode.item_values.len())[i];
                    values[first + i] = driven.drive(target, &value.animation, value.precision, t);
                }
                let out = self.frame_outputs(
                    state,
                    Run {
                        item: Some((index, item)),
                        index: index_of(index),
                        values: &values,
                    },
                    items.len(),
                );
                self.last.insert(item.id, out.clone());
                outputs[index] = Some(out);
                measured.unit(cpu.taken().saturating_sub(before));
            }
            self.resume = resume;
        }

        let output = Size::new(state.output_width, state.output_height)
            .ok()
            .map(Rect::from_size);
        let mut nodes = Vec::new();
        let mut faults = Vec::new();
        let mut keep = |built: Built| match built {
            Built::Drawn(node) => nodes.push(node),
            Built::Hidden => {}
            Built::Faulty(fault) => faults.push(fault),
        };
        for (place, template) in mode.templates.iter().enumerate() {
            if template.for_each {
                for (index, (item, out)) in items.iter().zip(&outputs).enumerate() {
                    if let Some(out) = out {
                        keep(node(place, template, out, Some((index, item)), output));
                    }
                }
            } else if let Some(out) = &once {
                keep(node(place, template, out, None, output));
            }
        }
        nodes.sort_by(|a, b| {
            b.depth
                .partial_cmp(&a.depth)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        self.frame = Frame {
            nodes,
            measured,
            faults,
        };
        &self.frame
    }

    /// The frame program's outputs for `run`.
    fn frame_outputs(&mut self, state: &FrameState, run: Run<'_>, count: usize) -> Vec<f64> {
        let checked = &self.mode.frame;
        let inputs = inputs(checked, &self.frame_program, state, run, count);
        let mut out = checked.program.new_state();
        if self
            .solver
            .run(&checked.program, checked.entry, &mut out, &inputs)
            .is_err()
        {
            out.fill(f64::NAN);
        }
        out
    }
}

/// A target program's value for `item` (none: the run of no item) at INDEX `index`; NaN if it
/// does not run.
fn run_target(
    solver: &mut Solver,
    (checked, bound): (&Checked, &Bound),
    state: &FrameState,
    item: Option<(usize, &Item)>,
    index: f64,
    count: usize,
) -> f64 {
    let run = Run {
        item,
        index,
        values: &[],
    };
    let inputs = inputs(checked, bound, state, run, count);
    let mut out = [0.0];
    match solver.run(&checked.program, checked.entry, &mut out, &inputs) {
        Ok(()) => out[0],
        Err(_) => f64::NAN,
    }
}

/// A program's input values for `run`, in its inputs' order.
fn inputs(
    checked: &Checked,
    bound: &Bound,
    state: &FrameState,
    run: Run<'_>,
    count: usize,
) -> Vec<f64> {
    let edge = |i: usize| {
        run.item
            .map_or(state.output_rect[i], |(_, item)| item.edges[i])
    };
    (checked.inputs.iter().zip(&bound.configs))
        .map(|(input, config)| match input {
            Input::Config(_) => *config,
            Input::Value(v) => run.values.get(*v).copied().unwrap_or(0.0),
            Input::Symbol(symbol) => match symbol {
                Symbol::Open => state.open,
                Symbol::Index => run.index,
                Symbol::Count => count as f64,
                Symbol::Choice => state.choice,
                Symbol::ChoiceMotion => state.choice_motion,
                Symbol::DragX => state.drag_x,
                Symbol::DragY => state.drag_y,
                Symbol::Wheel => state.wheel,
                Symbol::OutputWidth => state.output_width,
                Symbol::OutputHeight => state.output_height,
                Symbol::ItemLeft => edge(0),
                Symbol::ItemTop => edge(1),
                Symbol::ItemRight => edge(2),
                Symbol::ItemBottom => edge(3),
                Symbol::Rows => state.rows,
                Symbol::Columns => state.columns,
            },
        })
        .collect()
}

/// `template`'s node from the frame outputs `out` (for `item`), if it is drawn (the module's
/// table), else whether that is the mode's fault.
fn node(
    place: usize,
    template: &Template,
    out: &[f64],
    item: Option<(usize, &Item)>,
    output: Option<Rect<f64, OutputPhysical>>,
) -> Built {
    let fault = |why| {
        Built::Faulty(Fault {
            template: place,
            item: item.map(|(index, _)| index),
            why,
        })
    };
    let read = |at: usize| out.get(at).copied().filter(|v| v.is_finite());
    let mut rows = [[0.0; 3]; 3];
    for (i, v) in rows.iter_mut().flatten().enumerate() {
        let Some(read) = read(template.transform + i) else {
            return fault(Why::NotFinite);
        };
        *v = read;
    }
    let Some(depth) = template.depth.map_or(Some(0.0), read) else {
        return fault(Why::NotFinite);
    };
    let tint = match template.tint {
        Some(at) => match (read(at), read(at + 1)) {
            (Some(brightness), Some(alpha)) => Tint {
                brightness: brightness.clamp(0.0, 1.0),
                alpha: alpha.clamp(0.0, 1.0),
            },
            _ => return fault(Why::NotFinite),
        },
        None => Tint {
            brightness: 1.0,
            alpha: 1.0,
        },
    };
    let clip = match (template.view, item, output) {
        (View::Group, _, Some(output)) | (View::WindowsInPlace, None, Some(output)) => output,
        (View::Window | View::WindowsInPlace, Some((_, item)), _) => item.content,
        _ => return Built::Hidden,
    };
    let (w, h) = (clip.width(), clip.height());
    if !(w > 0.0 && h > 0.0) {
        return Built::Hidden;
    }
    let onto_unit = Homography::from_rows([
        [1.0 / w, 0.0, -clip.left() / w],
        [0.0, 1.0 / h, -clip.top() / h],
        [0.0, 0.0, 1.0],
    ]);
    let transform: Homography<OutputPhysical, OutputPhysical> = Homography::from_rows(rows);
    let map = onto_unit.then(&transform);
    let quad = match map.project(clip) {
        Ok(quad) if quad.faces_front() => quad,
        Ok(_) | Err(ProjectionError::EdgeOn) => return Built::Hidden,
        Err(ProjectionError::NearPlane) => return fault(Why::NearPlane),
        Err(ProjectionError::NotFinite) => return fault(Why::NotFinite),
    };
    let Some(back) = map.inverse() else {
        return Built::Hidden;
    };
    // Outside the tests the quad only tells whether the node faces the viewer.
    #[cfg(not(test))]
    let _ = quad;
    Built::Drawn(Node {
        template: place,
        item: item.map(|(index, item)| (index, item.id)),
        view: template.view,
        panels: template.panels,
        #[cfg(test)]
        transform,
        map,
        clip,
        #[cfg(test)]
        quad,
        depth,
        tint,
        fold: None,
        back,
    })
}
