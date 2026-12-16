// SPDX-License-Identifier: GPL-3.0-or-later
//! The copy's default tier's condition on an overview mode (m7-plan 4.8: "the mark, and an
//! evaluation at fixed times that is finite, every corner `w > ε`"; J-6684): the mode's frame
//! evaluated over a reference world at kokeWM's fixed states and times draws no node it
//! faults on (`scene::Fault`: an output that is not finite, a corner on the near plane). A
//! node that shows its back, or has no area, is the mode's look, not a fault.
//!
//! | Fixed | |
//! |---|---|
//! | the world | a 1920x1080 output at scale 1; four items of the source (groups over the whole output, a 2×2 grid for a group grid; four windows apart) |
//! | the states | closed (OPEN 0, the first item chosen); half open on the second; open on the last; open with the drag's first axis at 1 and −2.5 and its second at ±0.3 (as its edge holds it), and the wheel at its ends, when the mode has them |
//! | the times | each state twice, from a scene of its own that first rests at the closed state, then from one that first rests at the open one (at 0 ms), the state then evaluated at 0, 16, 100, 300, 1,000 and 3,000 ms: the driven values on their way from either end and at rest (CX10-3) |

use std::rc::Rc;
use std::time::Duration;

use koke_geom::{OutputPhysical, Point, Rect, Size};
use koke_time::MonoTime;

use super::check::DeclaredMode;
use super::choice::{Place, index, row};
use super::mode::{ItemId, Source};
use super::rules::DragAxis;
use super::scene::{ConfigValues, FrameState, Item, Scene, Why};
use crate::fx::CpuMeter;
use crate::wm::groups::GroupId;

/// Why a mode does not hold the default tier's condition.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub(crate) enum Unsound {
    /// An output a node reads is not finite.
    #[error("template {template}'s node of item {item:?} is not finite at fixed state {state}")]
    NotFinite {
        template: usize,
        item: Option<usize>,
        state: usize,
    },
    /// A corner of a node lies on or behind the near plane (`w ≤ ε`).
    #[error("template {template}'s node of item {item:?} does not project at fixed state {state}")]
    NearPlane {
        template: usize,
        item: Option<usize>,
        state: usize,
    },
}

/// The reference output's physical size.
const OUTPUT: (f64, f64) = (1920.0, 1080.0);
/// The times each fixed state is evaluated at, in ms from the scene's opening.
const TIMES: [u64; 6] = [0, 16, 100, 300, 1_000, 3_000];
/// The fixed states the others are reached from: closed, and open on the last item.
const CLOSED: usize = 0;
const OPEN: usize = 2;

/// No evaluation takes time: the condition is not the CPU watch's.
#[derive(Debug)]
struct Untimed;

impl CpuMeter for Untimed {
    fn taken(&self) -> Duration {
        Duration::ZERO
    }
}

/// Whether `mode` holds the condition (the module's tables), its config paths read from
/// `config`.
pub(crate) fn sound(mode: &Rc<DeclaredMode>, config: &dyn ConfigValues) -> Result<(), Unsound> {
    let (items, places) = reference(mode.properties.source);
    let columns = places.iter().map(|p| p.0 + 1).max().unwrap_or(1);
    let rows = places.iter().map(|p| p.1 + 1).max().unwrap_or(1);
    let indices: Vec<f64> = places.iter().map(|&p| index(p, columns)).collect();
    let states = states(mode, &indices, rows as f64, columns as f64);
    let (closed, open) = (states[CLOSED], states[OPEN]);
    let fault = |frame: &super::scene::Frame, state: usize| {
        frame.faults.first().map(|fault| {
            let (template, item) = (fault.template, fault.item);
            match fault.why {
                Why::NotFinite => Unsound::NotFinite {
                    template,
                    item,
                    state,
                },
                Why::NearPlane => Unsound::NearPlane {
                    template,
                    item,
                    state,
                },
            }
        })
    };
    let at = |ms: u64| {
        MonoTime::ORIGIN
            .checked_add(Duration::from_millis(ms))
            .unwrap_or(MonoTime::ORIGIN)
    };
    for (n, state) in states.iter().enumerate() {
        for (from, base) in [(CLOSED, closed), (OPEN, open)] {
            let mut scene = Scene::open(Rc::clone(mode), config);
            let frame = scene.evaluate_indexed(at(0), &base, &items, &indices, &Untimed);
            if let Some(unsound) = fault(frame, from) {
                return Err(unsound);
            }
            for ms in TIMES {
                let frame = scene.evaluate_indexed(at(ms), state, &items, &indices, &Untimed);
                if let Some(unsound) = fault(frame, n) {
                    return Err(unsound);
                }
            }
        }
    }
    Ok(())
}

/// The reference world's items of `source`, and their places.
fn reference(source: Source) -> (Vec<Item>, Vec<Place>) {
    let (w, h) = OUTPUT;
    let rect = |x: f64, y: f64, rw: f64, rh: f64| {
        Rect::new(Point::new(x, y), Size::new(rw, rh).expect("a size")).expect("a rect")
    };
    let whole: Rect<f64, OutputPhysical> = rect(0.0, 0.0, w, h);
    match source {
        Source::GroupGrid | Source::GroupRow => {
            let items = (1..=4)
                .map(|n| Item {
                    id: ItemId::Group(GroupId(n)),
                    edges: [0.0, 0.0, w, h],
                    content: whole,
                })
                .collect();
            let places = if source == Source::GroupGrid {
                vec![(0, 0), (1, 0), (0, 1), (1, 1)]
            } else {
                row(4)
            };
            (items, places)
        }
        Source::OutputWindows | Source::ShownOutputWindows => {
            let windows = [
                (100.0, 100.0, 600.0, 400.0),
                (800.0, 200.0, 600.0, 500.0),
                (200.0, 600.0, 400.0, 300.0),
                (1000.0, 50.0, 800.0, 350.0),
            ];
            let items = (windows.iter().zip(1..))
                .map(|(&(x, y, rw, rh), n)| Item {
                    id: ItemId::Window(koke_policy::contract::PolicyWindowId {
                        index: n,
                        generation: 0,
                    }),
                    edges: [x, y, x + rw, y + rh],
                    content: rect(x, y, rw, rh),
                })
                .collect();
            (items, row(4))
        }
    }
}

/// The fixed states of `mode` (the module's table) over items of `indices`.
fn states(mode: &DeclaredMode, indices: &[f64], rows: f64, columns: f64) -> Vec<FrameState> {
    let (w, h) = OUTPUT;
    let base = FrameState {
        output_width: w,
        output_height: h,
        output_rect: [0.0, 0.0, w, h],
        rows,
        columns,
        ..FrameState::default()
    };
    let chosen = |open: f64, item: usize| {
        let choice = indices.get(item).copied().unwrap_or(0.0);
        FrameState {
            open,
            choice,
            choice_motion: choice,
            ..base
        }
    };
    let last = indices.len().saturating_sub(1);
    let mut states = vec![chosen(0.0, 0), chosen(0.5, 1), chosen(1.0, last)];
    if let Some(drag) = &mode.drag {
        for (x, y) in [(1.0, 0.3), (-2.5, -0.3)] {
            let mut second = DragAxis::new(0.0, drag.edge_y);
            second.moved(y, 1.0);
            states.push(FrameState {
                drag_x: x,
                drag_y: second.value(),
                ..chosen(1.0, 0)
            });
        }
    }
    if let Some(wheel) = &mode.wheel {
        for end in [wheel.min, wheel.max] {
            states.push(FrameState {
                wheel: end,
                ..chosen(1.0, 0)
            });
        }
    }
    states
}
