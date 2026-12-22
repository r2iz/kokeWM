// SPDX-License-Identifier: GPL-3.0-or-later
//! A backend's loop over a fixture's outputs without a renderer (tests; judgment-log 146.5):
//! each turn takes the redraw requests, answers the frame callbacks they name, asks the
//! outputs the backends would ask, builds each asked output's scene and redraws it, as the
//! backends do; whether its frame changed is told by [`OutputDigest`], what the output would
//! draw read from the state's tables without drawing. An output not asked whose digest moved
//! since its last draw shows something stale.
//!
//! What the digest does not see (judgment-log 146.5's J-11868): what only a renderer decides
//! (planes, direct scanout, the encode's damage, the output's color), fx's looks beyond a
//! window's rotation and opacity, ghosts and crossfades. Its ids are the process's (object
//! ids, revision ids): compare a digest with one of the same fixture only.

mod equivalence_tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::PoisonError;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use koke_time::MonoTime;
use smithay::backend::renderer::utils::{CommitCounter, RendererSurfaceStateUserData};
use smithay::desktop::utils::with_surfaces_surface_tree;
use smithay::desktop::{LayerSurface, PopupManager, Window};
use smithay::input::pointer::CursorImageStatus;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::Transform;
use smithay::wayland::compositor::{SubsurfaceCachedState, SurfaceData, with_states};

use super::State;
use super::color::revision::WindowColors;
use super::presentation::{Redraw, Shown};
use crate::input::OutputId;
use crate::output::FrameId;
use crate::testkit::client::TestClient;
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;

/// The refresh of the loop's outputs: a turn is one frame of 60 Hz.
pub(super) const FRAME_60: Duration = Duration::from_nanos(16_666_667);

/// Which outputs the loop asks to draw.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Asks {
    /// Those the requests ask ([`super::redraw::RedrawRequests::hand_out`]), as the
    /// backends do.
    Routed,
    /// Every output on any damage, as before the damage was kept per output.
    Everywhere,
}

/// The loop over a fixture's outputs.
#[derive(Debug)]
pub(super) struct FrameLoop {
    asks: Asks,
    next: u64,
    /// What each output drew last.
    last: BTreeMap<OutputId, OutputDigest>,
    /// The outputs whose frames do not show until the test shows or discards them.
    held: BTreeSet<OutputId>,
    /// The frames held outputs queued, oldest first.
    queued: BTreeMap<OutputId, Vec<FrameId>>,
    /// The outputs asked while a frame of theirs was queued: they draw once it goes.
    owed: BTreeSet<OutputId>,
    /// The outputs whose next tick answers what waits (a latched barrier, callbacks answered
    /// too recently).
    ticks: BTreeSet<OutputId>,
}

/// What one turn did.
#[derive(Debug, Default)]
pub(super) struct Turn {
    /// The outputs asked to draw.
    pub(super) asked: BTreeSet<OutputId>,
    /// The outputs not asked whose digest is not that of their last draw: (output, last,
    /// now).
    pub(super) stale: Vec<(OutputId, Box<OutputDigest>, Box<OutputDigest>)>,
}

impl FrameLoop {
    /// A loop that asks as `asks` says.
    pub(super) fn new(asks: Asks) -> Self {
        Self {
            asks,
            next: 1,
            last: BTreeMap::new(),
            held: BTreeSet::new(),
            queued: BTreeMap::new(),
            owed: BTreeSet::new(),
            ticks: BTreeSet::new(),
        }
    }

    /// One iteration at `now` (the thread's clock pinned there by the caller): the ticks
    /// owed from the turn before and the fallback's deadline, the requests, the frame
    /// callbacks they name, then the asked outputs' scenes and redraws in output order.
    pub(super) fn turn(
        &mut self,
        fixture: &mut Fixture,
        clients: &mut [&mut TestClient],
        now: MonoTime,
    ) -> Turn {
        let ticks: Vec<OutputId> = std::mem::take(&mut self.ticks)
            .into_iter()
            .filter(|o| !self.held.contains(o))
            .collect();
        for o in ticks {
            if fixture
                .state_mut()
                .send_frame_callbacks(o, now, Some(FRAME_60))
            {
                self.ticks.insert(o);
            }
        }
        if fixture
            .state()
            .frame_callbacks_deadline()
            .is_some_and(|at| at <= now)
        {
            fixture.state_mut().frame_callbacks_due(now);
        }
        fixture.settle(clients).expect("settled");

        let redraw = fixture.state_mut().take_redraw();
        let outputs: Vec<OutputId> = fixture.state().outputs.iter().map(|(o, _)| o).collect();
        for &o in &redraw.frame_callbacks {
            if !self.held.contains(&o)
                && fixture
                    .state_mut()
                    .send_frame_callbacks(o, now, Some(FRAME_60))
            {
                self.ticks.insert(o);
            }
        }
        let mut asked: BTreeSet<OutputId> = match self.asks {
            Asks::Routed => redraw
                .hand_out(outputs.iter().copied(), false, now)
                .asked
                .into_iter()
                .map(|(o, _)| o)
                .collect(),
            Asks::Everywhere if redraw.iteration_damage().is_some() => {
                outputs.iter().copied().collect()
            }
            Asks::Everywhere => BTreeSet::new(),
        };
        asked.extend(redraw.animating.iter().copied());
        asked.retain(|o| outputs.contains(o));
        let mut turn = Turn {
            asked: asked.clone(),
            stale: Vec::new(),
        };
        for &o in &outputs {
            let draws = asked.contains(&o) || self.owed.contains(&o);
            if draws && self.queued.get(&o).is_some_and(|q| !q.is_empty()) {
                // A frame waits: the presenter draws once it goes.
                self.owed.insert(o);
                continue;
            }
            if draws {
                self.owed.remove(&o);
                self.draw(fixture.state_mut(), o, now);
            } else if let Some(last) = self.last.get(&o) {
                let digest = OutputDigest::of(fixture.state(), o, now);
                if *last != digest {
                    turn.stale
                        .push((o, Box::new(last.clone()), Box::new(digest)));
                }
            }
        }
        fixture.settle(clients).expect("settled");
        turn
    }

    /// Output `o` draws its frame of `now`: its scene, then its redraw, unchanged if its
    /// digest is its last draw's, else a frame that shows at once unless `o` is held.
    fn draw(&mut self, state: &mut State, o: OutputId, now: MonoTime) {
        let locked = state.scene_at(o, now).lock.is_some();
        let digest = OutputDigest::of(state, o, now);
        if self.last.get(&o) == Some(&digest) {
            if state.output_redrawn(o, Redraw::Unchanged) {
                self.ticks.insert(o);
            }
            if locked {
                state.lock_frame_shown(o);
            }
            return;
        }
        let frame = FrameId(self.next);
        self.next += 1;
        if state.output_redrawn(o, Redraw::Submitted(frame)) {
            self.ticks.insert(o);
        }
        if self.held.contains(&o) {
            self.queued.entry(o).or_default().push(frame);
        } else {
            state.frame_shown(o, frame, Shown::committed(now));
            if locked {
                state.lock_frame_shown(o);
            }
        }
        self.last.insert(o, digest);
    }

    /// Output `o`'s frames do not show from now on until [`Self::show_held`] or
    /// [`Self::discard_held`].
    pub(super) fn hold(&mut self, o: OutputId) {
        self.held.insert(o);
    }

    /// Output `o`'s held frames show at `now` (the newest; the older ones never will), and
    /// its frames show at once again.
    pub(super) fn show_held(&mut self, state: &mut State, o: OutputId, now: MonoTime) {
        self.held.remove(&o);
        if let Some(&newest) = self.queued.remove(&o).unwrap_or_default().last() {
            state.frame_shown(o, newest, Shown::committed(now));
        }
        self.ticks.insert(o);
    }

    /// Output `o`'s held frames never show, and it draws again at its next turn (its
    /// presenter repaints); its frames show at once again.
    pub(super) fn discard_held(&mut self, state: &mut State, o: OutputId) {
        self.held.remove(&o);
        if let Some(&newest) = self.queued.remove(&o).unwrap_or_default().last() {
            state.frame_discarded(o, newest);
        }
        self.last.remove(&o);
        self.owed.insert(o);
        self.ticks.insert(o);
    }

    /// Whether the loop has nothing left of its own but what its held outputs keep: no tick
    /// owed, no draw owed by an output whose frames show.
    pub(super) fn settled(&self) -> bool {
        self.ticks.is_empty() && self.owed.is_subset(&self.held)
    }
}

/// What an output would draw, read from the state's tables (see the module
/// documentation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OutputDigest {
    /// The windows drawn on it, front to back.
    windows: Vec<WindowDigest>,
    /// Its layer surfaces, front to back.
    layers: Vec<LayerDigest>,
    /// Whether the session is locked, and its lock surface's tree.
    lock: (bool, Option<TreeDigest>),
    /// What every output's digest holds: what asks every output in this step.
    global: GlobalDigest,
}

/// What asks every output: the pointer, its cursor, the drag's icon and the input method's
/// popups; every window while a mode draws them anywhere.
#[derive(Clone, Debug, PartialEq, Eq)]
struct GlobalDigest {
    pointer: Option<(u64, u64)>,
    cursor: CursorDigest,
    drag_icon: Option<((u64, u64), TreeDigest)>,
    input_popups: Vec<((i32, i32), TreeDigest)>,
    every_window: Option<Vec<WindowDigest>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CursorDigest {
    Hidden,
    Named(String),
    Surface(TreeDigest),
}

/// A layer surface as its output draws it: where it is, its tree, its colors.
#[derive(Clone, Debug, PartialEq, Eq)]
struct LayerDigest {
    geometry: (i32, i32, i32, i32),
    tree: TreeDigest,
    colors: WindowColors,
}

/// The bits of a surface's view: src (x, y, w, h), dst (w, h), offset (x, y).
#[derive(Clone, Debug, PartialEq, Eq)]
struct ViewDigest {
    src: [u64; 4],
    dst: (i32, i32),
    offset: (i32, i32),
}

/// A window as an output draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct WindowDigest {
    id: WindowId,
    /// Its frame at rest (the bits of its rect).
    rest: [u64; 4],
    shown: bool,
    rotation: u64,
    tilt: crate::fx::Tilt,
    opacity: u64,
    decoration: Option<u64>,
    tree: TreeDigest,
    /// Its popups' places in the window.
    popups: Vec<(ObjectId, (i32, i32))>,
    colors: WindowColors,
}

/// The surfaces of a tree, its popups' trees after it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct TreeDigest(Vec<SurfaceDigest>);

/// A surface's content as a renderer would take it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SurfaceDigest {
    id: ObjectId,
    commit: Option<CommitCounter>,
    buffer: Option<(i32, i32)>,
    scale: i32,
    transform: Option<Transform>,
    view: Option<ViewDigest>,
    location: (i32, i32),
}

impl OutputDigest {
    /// What output `o` would draw at `at`.
    pub(super) fn of(state: &State, o: OutputId, at: MonoTime) -> Self {
        let area = state
            .outputs
            .get(o)
            .map(|entry| entry.frame.logical_rect().to_f64());
        let locked = state.session_locked();
        let windows = match area {
            Some(area) if !locked => state
                .windows_drawn_on(&area, at)
                .into_iter()
                .filter_map(|(id, _, shown)| WindowDigest::of(state, id, shown))
                .collect(),
            _ => Vec::new(),
        };
        let layers = state
            .live_layers_on(o)
            .into_iter()
            .map(|(layer, geometry)| LayerDigest {
                geometry,
                tree: TreeDigest::of_layer(&layer),
                colors: WindowColors::of_layer_surface(&layer),
            })
            .collect();
        let lock = state
            .lock_surfaces()
            .into_iter()
            .find_map(|(id, surface)| (id == o).then(|| TreeDigest::of_tree(&surface)));
        Self {
            windows,
            layers,
            lock: (locked, lock),
            global: GlobalDigest::of(state),
        }
    }
}

impl GlobalDigest {
    fn of(state: &State) -> Self {
        let bits = |x: f64, y: f64| (x.to_bits(), y.to_bits());
        let pointer = state.input.pointer_inside().then(|| {
            let at = state.pointer_location();
            bits(at.x(), at.y())
        });
        let cursor = match state.cursor_shown() {
            CursorImageStatus::Hidden => CursorDigest::Hidden,
            CursorImageStatus::Named(shape) => CursorDigest::Named(format!("{shape:?}")),
            CursorImageStatus::Surface(surface) => {
                CursorDigest::Surface(TreeDigest::of_tree(&surface))
            }
        };
        let drag_icon = state.drag_icon().map(|icon| {
            (
                bits(icon.loc.x(), icon.loc.y()),
                TreeDigest::of_tree(&icon.surface),
            )
        });
        let input_popups = state
            .input_popups_shown()
            .into_iter()
            .map(|(surface, placement)| {
                let at = placement.position;
                ((at.x(), at.y()), TreeDigest::of_tree(&surface))
            })
            .collect();
        let every_window = state.modes_draw_windows().then(|| {
            state
                .windows
                .stacked()
                .filter_map(|(id, _, _, shown)| WindowDigest::of(state, id, shown))
                .collect()
        });
        Self {
            pointer,
            cursor,
            drag_icon,
            input_popups,
            every_window,
        }
    }
}

impl WindowDigest {
    fn of(state: &State, id: WindowId, shown: bool) -> Option<Self> {
        let window = state.windows.get(id)?.window();
        let rest = state.windows.rect(id)?;
        let toplevel = window.toplevel().map(|t| t.wl_surface().clone());
        let popups = toplevel
            .iter()
            .flat_map(PopupManager::popups_for_surface)
            .map(|(popup, at)| (popup.wl_surface().id(), (at.x, at.y)))
            .collect();
        Some(Self {
            id,
            rest: [
                rest.left().to_bits(),
                rest.top().to_bits(),
                rest.width().to_bits(),
                rest.height().to_bits(),
            ],
            shown,
            rotation: state.fx.rotation(id).to_bits(),
            tilt: state.fx.tilt(id),
            opacity: state.fx.opacity(id).to_bits(),
            decoration: state.decoration_revision(id).map(|r| r.id().get()),
            tree: TreeDigest::of_window(window),
            popups,
            colors: WindowColors::of(window),
        })
    }
}

impl TreeDigest {
    /// `surface`'s tree.
    pub(super) fn of_tree(surface: &WlSurface) -> Self {
        let mut surfaces = Vec::new();
        with_surfaces_surface_tree(surface, |surface, states| {
            surfaces.push(SurfaceDigest::of(surface, states));
        });
        Self(surfaces)
    }

    fn of_window(window: &Window) -> Self {
        let mut surfaces = Vec::new();
        window.with_surfaces(|surface, states| surfaces.push(SurfaceDigest::of(surface, states)));
        Self(surfaces)
    }

    fn of_layer(layer: &LayerSurface) -> Self {
        let mut surfaces = Vec::new();
        layer.with_surfaces(|surface, states| surfaces.push(SurfaceDigest::of(surface, states)));
        Self(surfaces)
    }
}

impl SurfaceDigest {
    fn of(surface: &WlSurface, states: &SurfaceData) -> Self {
        let location = states
            .cached_state
            .get::<SubsurfaceCachedState>()
            .current()
            .location;
        let renderer = states
            .data_map
            .get::<RendererSurfaceStateUserData>()
            .map(|data| {
                let data = data.lock().unwrap_or_else(PoisonError::into_inner);
                let view = data.view().map(|view| ViewDigest {
                    src: [
                        view.src.loc.x.to_bits(),
                        view.src.loc.y.to_bits(),
                        view.src.size.w.to_bits(),
                        view.src.size.h.to_bits(),
                    ],
                    dst: (view.dst.w, view.dst.h),
                    offset: (view.offset.x, view.offset.y),
                });
                (
                    data.current_commit(),
                    data.buffer_size().map(|size| (size.w, size.h)),
                    data.buffer_scale(),
                    data.buffer_transform(),
                    view,
                )
            });
        Self {
            id: surface.id(),
            commit: renderer.as_ref().map(|r| r.0),
            buffer: renderer.as_ref().and_then(|r| r.1),
            scale: renderer.as_ref().map_or(1, |r| r.2),
            transform: renderer.as_ref().map(|r| r.3),
            view: renderer.and_then(|r| r.4),
            location: (location.x, location.y),
        }
    }
}

/// Counts an applied commit of `surface` (the compositor's commit handler, in tests).
pub(super) fn count_applied(surface: &WlSurface) {
    with_states(surface, |states| {
        states
            .data_map
            .insert_if_missing_threadsafe(AppliedCommits::default);
        if let Some(count) = states.data_map.get::<AppliedCommits>() {
            count.0.fetch_add(1, Ordering::Relaxed);
        }
    });
}

/// The commits applied so far of the surface of `states`.
pub(super) fn applied(states: &SurfaceData) -> u64 {
    states
        .data_map
        .get::<AppliedCommits>()
        .map_or(0, |count| count.0.load(Ordering::Relaxed))
}

/// The applied commits of a surface, in its data map.
#[derive(Debug, Default)]
struct AppliedCommits(AtomicU64);
