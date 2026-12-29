// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a grant's pointer shows on the desktop. Asked for every frame: it sends nothing,
//! ends no route and never looks at the client's process.

#[cfg(all(test, feature = "testkit"))]
mod tests;

use smithay::backend::renderer::utils::RendererSurfaceStateUserData;
use smithay::desktop::{PopupManager, layer_map_for_output};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{TraversalAction, with_surface_tree_downward};
use smithay::wayland::shell::wlr_layer::Layer;

use super::{Position, State, WindowId};
use crate::app::agent::{Grant, Scope};
use crate::app::focus::{FocusTarget, Hit};
use crate::app::windows::root_surface;
use crate::wm::Desk;

/// Where a route's pointer was last delivered.
#[derive(Debug, PartialEq)]
pub(super) struct Pointed {
    pub(super) scope: Scope,
    /// As `scope` counts, so that a window carries it along.
    pub(super) position: Position,
    pub(super) window: WindowId,
    /// The surface that has the pointer while a button is down.
    pub(super) held: Option<WlSurface>,
}

impl State {
    /// The hotspot of `grant`'s pointer on the desktop and whether it holds a button; `None`
    /// while it is nowhere or what it points at does not show there.
    pub(in crate::app) fn agent_cursor(&self, grant: &Grant) -> Option<(Position, bool)> {
        let pointed = self.agent_pointed(grant.id)?;
        if pointed.scope != grant.scope
            || self.session_locked()
            || self.mode_owns_keyboard()
            || self.mode_owns_pointer()
            || self.modes_draw_windows()
        {
            return None;
        }
        self.windows.shown_at(pointed.window)?;
        let at = self.agent_at(pointed.scope, pointed.position)?;
        if let Some(surface) = &pointed.held {
            if !surface.is_alive() {
                return None;
            }
            self.surface_origin(&root_surface(surface))?;
        }
        let held = pointed.held.is_some();
        self.agent_shows_at(pointed.window, at, held)
            .then_some((at, held))
    }

    pub(super) fn agent_pointed(&self, grant: u64) -> Option<Pointed> {
        if let Some(route) = self.agent_seats.existing.get(&grant) {
            return route.pointed();
        }
        self.agent_seats.live.get(&grant)?.pointed()
    }

    /// Whether nothing in front of `window` is at `at`, and it is there itself unless a drag
    /// `held` from it goes on elsewhere.
    fn agent_shows_at(&self, window: WindowId, at: Position, held: bool) -> bool {
        let Some((output, _)) = (self.outputs.lit())
            .find(|(_, output)| output.frame.logical_rect().to_f64().contains_point(at))
        else {
            return false;
        };
        let desk = self.outputs.desk_of(output);
        if self.windows.desk(window) != desk {
            return false;
        }
        let over_top = self.front_fullscreen(output).contains(&window);
        if self.agent_panel_drawn_at(desk, at, over_top) {
            return false;
        }
        let above: Vec<WindowId> = (self.windows.shown())
            .map(|(id, ..)| id)
            .take_while(|&id| id != window)
            .filter(|&id| self.windows.desk(id) == desk)
            .collect();
        if above.iter().any(|&id| self.agent_window_drawn_at(id, at)) {
            return false;
        }
        match self.scene_hit(desk, at) {
            Some(
                Hit::Surface {
                    target: FocusTarget::Window(id),
                    ..
                }
                | Hit::Decoration(id, _),
            ) if id != window => held && !above.contains(&id),
            Some(Hit::Surface {
                target: FocusTarget::Window(_),
                ..
            }) => true,
            // Those in front were looked at above.
            Some(
                Hit::Surface {
                    target: FocusTarget::Layer(_),
                    ..
                }
                | Hit::Decoration(..),
            )
            | None => held,
            Some(Hit::Surface { .. } | Hit::Cover) => false,
        }
    }

    /// Whether a surface of the layer shell in front of the windows of `desk`, or an input
    /// method's popup there, draws at `at`, also where it takes no input. A window `over_top`
    /// is in front of the top layer.
    fn agent_panel_drawn_at(&self, desk: Desk, at: Position, over_top: bool) -> bool {
        let ime = self.input_popups_shown();
        if (ime.iter()).any(|(root, place)| {
            self.outputs.desk_of(place.output) == desk
                && tree_draws_at(root, place.position.to_f64(), at, true)
        }) {
            return true;
        }
        let layers: &[Layer] = if over_top {
            &[Layer::Overlay]
        } else {
            &[Layer::Overlay, Layer::Top]
        };
        // Collected first: finding a surface's origin locks its output's map again.
        let roots: Vec<WlSurface> = (self.outputs.on_desk(desk))
            .filter(|(_, output)| output.lit)
            .flat_map(|(_, output)| {
                let map = layer_map_for_output(&output.output);
                (layers.iter())
                    .flat_map(|&layer| map.layers_on(layer))
                    .map(|surface| surface.wl_surface().clone())
                    .collect::<Vec<_>>()
            })
            .collect();
        roots
            .iter()
            .any(|root| self.agent_tree_drawn_at(root, at, true) || self.agent_popup_at(root, at))
    }

    /// Whether window `id` draws at `at`: its frame, or a subsurface or popup past it. The
    /// client's own shadow past the frame hides nothing.
    fn agent_window_drawn_at(&self, id: WindowId, at: Position) -> bool {
        if self.windows.rect(id).is_some_and(|r| r.contains_point(at)) {
            return true;
        }
        let Some(top) = (self.windows.get(id)).and_then(|record| record.window().toplevel()) else {
            return false;
        };
        let root = top.wl_surface();
        self.agent_tree_drawn_at(root, at, false) || self.agent_popup_at(root, at)
    }

    fn agent_popup_at(&self, root: &WlSurface, at: Position) -> bool {
        root.is_alive()
            && PopupManager::popups_for_surface(root)
                .any(|(popup, _)| self.agent_tree_drawn_at(popup.wl_surface(), at, true))
    }

    fn agent_tree_drawn_at(&self, root: &WlSurface, at: Position, with_root: bool) -> bool {
        root.is_alive()
            && self
                .surface_origin(root)
                .is_some_and(|origin| tree_draws_at(root, origin, at, with_root))
    }
}

/// Whether a mapped surface of the tree of `root`, whose (0, 0) is at `origin`, covers `at`,
/// whatever its input region; `root` itself counts only `with_root`.
fn tree_draws_at(root: &WlSurface, origin: Position, at: Position, with_root: bool) -> bool {
    let (x, y) = (at.x() - origin.x(), at.y() - origin.y());
    let mut draws = false;
    with_surface_tree_downward(
        root,
        (0., 0.),
        |_, states, &(left, top)| {
            let view = (states.data_map.get::<RendererSurfaceStateUserData>())
                .and_then(|state| state.lock().ok()?.view());
            match view {
                Some(view) => TraversalAction::DoChildren((
                    left + f64::from(view.offset.x),
                    top + f64::from(view.offset.y),
                )),
                None => TraversalAction::SkipChildren,
            }
        },
        |surface, states, &(left, top)| {
            let view = (states.data_map.get::<RendererSurfaceStateUserData>())
                .and_then(|state| state.lock().ok()?.view());
            if let Some(view) = view.filter(|_| with_root || surface != root) {
                let (left, top) = (
                    left + f64::from(view.offset.x),
                    top + f64::from(view.offset.y),
                );
                draws |= (left..left + f64::from(view.dst.w)).contains(&x)
                    && (top..top + f64::from(view.dst.h)).contains(&y);
            }
        },
        |_, _, _| true,
    );
    draws
}
