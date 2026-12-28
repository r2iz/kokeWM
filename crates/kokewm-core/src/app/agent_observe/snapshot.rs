// SPDX-License-Identifier: GPL-3.0-or-later
//! What lay where when an image was drawn, to refuse a point that means something else now.
//!
//! Two snapshots agree at a point if the same surfaces lie there, in the same order, at the
//! same places and with the same input regions. What a surface shows is no part of it: a clock
//! or a video never makes a point stale.

use std::hash::{DefaultHasher, Hash, Hasher};

use koke_geom::{GlobalLogical, Point, Rect, Scale120};
use smithay::backend::renderer::utils::RendererSurfaceStateUserData;
use smithay::desktop::{PopupManager, layer_map_for_output};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point as SmithayPoint};
use smithay::wayland::compositor::{
    RectangleKind, SurfaceAttributes, SurfaceData, TraversalAction, with_surface_tree_downward,
};

use crate::app::State;
use crate::wm::export::ExportId;
use crate::wm::ops::WindowMode;
use crate::wm::turn::WindowTurn;
use crate::wm::{Desk, WindowId};

type Position = Point<f64, GlobalLogical>;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Snapshot {
    ground: Ground,
    shown: Vec<Shown>,
}

/// What the coordinates are relative to: another ground makes every point stale.
#[derive(Clone, Debug, PartialEq)]
enum Ground {
    /// A window's geometry (where it lies in its surface, and its size). Not where the window
    /// is on the desktop: a move leaves the points of its own image valid.
    Window {
        toplevel: Option<ExportId>,
        geometry: [i32; 4],
        scale: Scale120,
    },
    /// The desktop, at a generation of the outputs, with the places of those that have a desk
    /// of their own, and the turned windows on it.
    Desktop {
        outputs: u64,
        apart: Vec<(Rect<f64, GlobalLogical>, Desk)>,
        turns: Vec<(Option<ExportId>, WindowTurn)>,
    },
}

impl Ground {
    /// Whose windows lie at `at`; a window's own ground is one desk.
    fn desk_at(&self, at: Position) -> Desk {
        let Self::Desktop { apart, .. } = self else {
            return Desk::Monitors;
        };
        let there = apart.iter().find(|(area, _)| area.contains_point(at));
        there.map_or(Desk::Monitors, |&(_, desk)| desk)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Shown {
    owner: Owner,
    desk: Desk,
    /// None for a window's frame.
    surface: Option<ObjectId>,
    rect: Rect<f64, GlobalLogical>,
    input: Option<u64>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Owner {
    /// A window, and whether it is drawn in front of the panels.
    Window(Option<ExportId>, bool),
    Layer,
    ImePopup,
}

impl Snapshot {
    /// Whether `at` is on something, and on the same as in `then`.
    pub(super) fn agrees_at(&self, then: &Self, at: Position) -> bool {
        self.ground == then.ground && self.under(at).eq(then.under(at))
    }

    pub(super) fn covers(&self, at: Position) -> bool {
        self.under(at).next().is_some()
    }

    fn under(&self, at: Position) -> impl Iterator<Item = &Shown> {
        let desk = self.ground.desk_at(at);
        (self.shown.iter()).filter(move |s| s.desk == desk && s.rect.contains_point(at))
    }

    fn push_tree(&mut self, (owner, desk): (Owner, Desk), root: &WlSurface, corner: Position) {
        let place = |states: &SurfaceData, parent: SmithayPoint<i32, Logical>| {
            let view = (states.data_map.get::<RendererSurfaceStateUserData>())?
                .lock()
                .ok()?
                .view()?;
            Some((parent + view.offset, view.dst))
        };
        with_surface_tree_downward(
            root,
            SmithayPoint::<i32, Logical>::default(),
            |_, states, &parent| match place(states, parent) {
                Some((at, _)) => TraversalAction::DoChildren(at),
                None => TraversalAction::SkipChildren,
            },
            |surface, states, &parent| {
                let Some((at, size)) = place(states, parent) else {
                    return;
                };
                let (x, y) = (corner.x() + f64::from(at.x), corner.y() + f64::from(at.y));
                let right = x + f64::from(size.w);
                let bottom = y + f64::from(size.h);
                if let Ok(rect) = Rect::from_edges(x, y, right, bottom) {
                    self.shown.push(Shown {
                        owner,
                        desk,
                        surface: Some(surface.id()),
                        rect,
                        input: input_region(states),
                    });
                }
            },
            |_, _, _| true,
        );
    }

    /// The popups of `root` (whose window geometry lies at `geometry` in it), placed as they
    /// are drawn, then its own tree.
    fn push_with_popups(
        &mut self,
        owner: (Owner, Desk),
        root: &WlSurface,
        geometry: SmithayPoint<i32, Logical>,
        corner: Position,
    ) {
        for (popup, location) in PopupManager::popups_for_surface(root) {
            let offset = geometry + location - popup.geometry().loc;
            let at = Point::new(
                corner.x() + f64::from(offset.x),
                corner.y() + f64::from(offset.y),
            );
            self.push_tree(owner, popup.wl_surface(), at);
        }
        self.push_tree(owner, root, corner);
    }
}

/// A digest of the input region: a client chooses how many rectangles it has.
fn input_region(states: &SurfaceData) -> Option<u64> {
    let mut cached = states.cached_state.get::<SurfaceAttributes>();
    let region = cached.current().input_region.as_ref()?;
    let mut digest = DefaultHasher::new();
    for (kind, rect) in &region.rects {
        let added = matches!(kind, RectangleKind::Add);
        (added, rect.loc.x, rect.loc.y, rect.size.w, rect.size.h).hash(&mut digest);
    }
    Some(digest.finish())
}

impl State {
    /// Window `id`'s surfaces and popups, from its geometry's corner.
    pub(super) fn window_snapshot(&self, id: WindowId) -> Option<Snapshot> {
        let window = self.windows.get(id)?.window();
        let geometry = window.geometry();
        let output = self.output_of_window(id)?;
        let toplevel = self.toplevel_list().id_of(id);
        let mut snapshot = Snapshot {
            ground: Ground::Window {
                toplevel,
                geometry: [
                    geometry.loc.x,
                    geometry.loc.y,
                    geometry.size.w,
                    geometry.size.h,
                ],
                scale: self.outputs.get(output)?.frame.scale(),
            },
            shown: Vec::new(),
        };
        let corner = Point::new(-f64::from(geometry.loc.x), -f64::from(geometry.loc.y));
        let root = window.toplevel()?.wl_surface();
        let owner = (Owner::Window(toplevel, false), Desk::Monitors);
        snapshot.push_with_popups(owner, root, geometry.loc, corner);
        Some(snapshot)
    }

    /// Everything the desktop shows, each kind of it front to back.
    pub(super) fn desktop_snapshot(&self) -> Snapshot {
        let mut snapshot = Snapshot {
            ground: Ground::Desktop {
                outputs: self.outputs.generation(),
                apart: (self.outputs.iter())
                    .map(|(id, entry)| (entry.frame, self.outputs.desk_of(id)))
                    .filter(|(_, desk)| *desk != Desk::Monitors)
                    .map(|(frame, desk)| (frame.logical_rect().to_f64(), desk))
                    .collect(),
                turns: (self.windows.shown())
                    .map(|(id, ..)| (self.toplevel_list().id_of(id), self.fx.window_turn(id)))
                    .filter(|(_, turn)| *turn != WindowTurn::default())
                    .collect(),
            },
            shown: Vec::new(),
        };
        for (id, record, frame) in self.windows.shown() {
            let window = record.window();
            let owner = Owner::Window(
                self.toplevel_list().id_of(id),
                self.windows.mode(id) == Some(WindowMode::Fullscreen),
            );
            let desk = self.windows.desk(id);
            let geometry = window.geometry().loc;
            let inner = self.geometry_corner(window, frame);
            let corner = Point::new(
                inner.x() - f64::from(geometry.x),
                inner.y() - f64::from(geometry.y),
            );
            if let Some(toplevel) = window.toplevel() {
                let owner = (owner, desk);
                snapshot.push_with_popups(owner, toplevel.wl_surface(), geometry, corner);
            }
            if let Ok(rect) = Rect::new(frame, self.frame_size(window)) {
                snapshot.shown.push(Shown {
                    owner,
                    desk,
                    surface: None,
                    rect,
                    input: None,
                });
            }
        }
        for (id, entry) in self.outputs.iter() {
            let owner = (Owner::Layer, self.outputs.desk_of(id));
            let origin = entry.frame.origin().to_f64();
            let map = layer_map_for_output(&entry.output);
            for layer in map.layers() {
                let Some(place) = map.layer_geometry(layer) else {
                    continue;
                };
                let corner = Point::new(
                    origin.x() + f64::from(place.loc.x),
                    origin.y() + f64::from(place.loc.y),
                );
                let none = SmithayPoint::default();
                snapshot.push_with_popups(owner, layer.wl_surface(), none, corner);
            }
        }
        for (surface, placement) in self.input_popups_shown() {
            let owner = (Owner::ImePopup, self.outputs.desk_of(placement.output));
            snapshot.push_tree(owner, &surface, placement.position.to_f64());
        }
        snapshot
    }
}
